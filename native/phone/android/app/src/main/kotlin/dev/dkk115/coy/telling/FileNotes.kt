package dev.dkk115.coy.telling

import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.FileQuestion
import dev.dkk115.coy.model.FileRef
import dev.dkk115.coy.model.Parcel
import dev.dkk115.coy.model.Stage
import dev.dkk115.coy.store.Passing
import dev.dkk115.coy.ui.Place
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.launch

/** What the phone tells about files while nobody looks. There is one for each [tag] at most. */
sealed interface FileNote {
    val tag: String
    val computer: String

    /** The computer's name, when there are several. */
    val name: String?

    /** May they go over mobile data? */
    data class Asks(
        val question: FileQuestion,
        /** The title of the session whose agent sends it. */
        val from: String?,
        override val name: String?,
    ) : FileNote {
        override val computer get() = question.computer
        override val tag get() = "$ASKS$computer/${question.comes}"
    }

    /** They have come since the person last looked, the newest last. */
    data class Came(override val computer: String, val files: List<Parcel>, override val name: String?) : FileNote {
        override val tag get() = "$CAME$computer"
    }

    /** They did not get through. */
    data class Lost(override val computer: String, val files: List<Parcel>, override val name: String?) : FileNote {
        override val tag get() = "$LOST$computer"
    }

    /** The person has paused them from the notification, and may go on there. */
    data class Paused(override val computer: String, val files: List<Parcel>, override val name: String?) : FileNote {
        override val tag get() = "$PAUSED$computer"
    }

    companion object {
        const val ASKS = "files/ask/"
        const val CAME = "files/came/"
        const val LOST = "files/lost/"
        const val PAUSED = "files/paused/"
    }
}

/** Where they hang: the notifications of the phone. */
interface FileBoard {
    /** [quietly]: the person has heard of it already. */
    fun put(note: FileNote, quietly: Boolean)

    fun takeFile(tag: String)

    /** The tags of those that hang there, also from an earlier run of the app. */
    fun filesThere(): Set<String>
}

/** Whether the person has the files of [computer] before their eyes. */
fun Looking.seesFiles(computer: String) = list || place == Place.Files(computer)

/** Whether they have this one: there, or on the card in the conversation whose agent has sent it. */
fun Looking.sees(file: Parcel) = seesFiles(file.ref.computer) || (file.agent != null && place == Place.Talk(file.agent))

/** Tells of files what the person would want to know and does not see. */
class FileTeller(
    private val computers: StateFlow<List<Computer>>,
    private val passing: StateFlow<Passing>,
    private val board: FileBoard,
    private val looking: StateFlow<Looking?>,
    private val veiled: StateFlow<Boolean>,
    private val scope: CoroutineScope,
) {
    private val notes = LinkedHashMap<String, FileNote>()

    /** How each file stood when it was last looked at. */
    private var before = HashMap<FileRef, Stage>()

    /** The computers whose files were seen once: what was there then is no news. */
    private val known = HashSet<String>()

    /** The files that the person was asked about. A question goes with the network, and is no news when both are back. */
    private val asked = HashSet<FileRef>()

    /** The files that were paused in the notification. */
    private var paused = emptySet<FileRef>()

    fun start() {
        // Questions of an earlier run have to be asked anew, by what holds now.
        board.filesThere().filter { it.startsWith(FileNote.ASKS) || it.startsWith(FileNote.PAUSED) }.forEach(board::takeFile)
        scope.launch { combine(computers, passing, looking, ::Triple).collect { (computers, passing, at) -> look(computers, passing, at) } }
        scope.launch { veiled.collect { notes.values.toList().forEach { board.put(it, quietly = true) } } }
    }

    fun paused(files: List<FileRef>) {
        paused = files.toSet()
    }

    /** These could not even be got ready to go to a computer, and stand in no list. */
    fun lost(computer: String, files: List<Parcel>) {
        val all = computers.value
        val name = all.find { it.id == computer }?.name?.takeIf { all.size > 1 }
        put(FileNote.Lost(computer, hanging<FileNote.Lost>("${FileNote.LOST}$computer") { it.files } + files, name))
    }

    private fun look(computers: List<Computer>, passing: Passing, at: Looking?) {
        fun name(id: String) = computers.find { it.id == id }?.name?.takeIf { computers.size > 1 }
        val questions =
            passing.questions
                .filter { question ->
                    at == null || question.files.any { !at.sees(it) }
                }.associateBy({ "${FileNote.ASKS}${it.computer}/${it.comes}" }) { it }
        asked.retainAll(passing.files.values.flatMapTo(HashSet()) { parcels -> parcels.all.map { it.ref } })
        for ((tag, question) in questions) {
            val old = (notes[tag] as? FileNote.Asks)?.question
            val session = question.files.singleOrNull()?.agent
            val from = computers.find { it.id == question.computer }?.sessions?.find { it.ref == session }?.title?.lineSequence()?.first()
            val note = FileNote.Asks(question, from, name(question.computer))
            val same = old != null && old.asks() == question.asks() && notes[tag] == note.copy(question = old)
            if (!same) put(note, quietly = !asked.addAll(question.files.map { it.ref }))
        }
        notes.keys.filter { it.startsWith(FileNote.ASKS) && it !in questions }.forEach(::take)

        for ((computer, parcels) in passing.files) {
            val name = name(computer)
            if (at?.seesFiles(computer) == true) {
                listOf(FileNote.CAME, FileNote.LOST, FileNote.PAUSED).forEach { take("$it$computer") }
            } else if (computer in known) {
                val news = parcels.all.filter { before[it.ref] != null && before[it.ref] != it.stage && at?.sees(it) != true }.sortedBy { it.changedAt }
                val came = news.filter { it.stage == Stage.Done && it.comes }
                if (came.isNotEmpty()) put(FileNote.Came(computer, hanging<FileNote.Came>("${FileNote.CAME}$computer") { it.files } + came, name))
                val lost = news.filter { it.stage == Stage.Failed }
                if (lost.isNotEmpty()) put(FileNote.Lost(computer, hanging<FileNote.Lost>("${FileNote.LOST}$computer") { it.files } + lost, name))
            }
            val still = parcels.all.filter { it.ref in paused && it.stage == Stage.Paused }
            val tag = "${FileNote.PAUSED}$computer"
            if (still.isEmpty()) {
                take(tag)
            } else if (at?.seesFiles(computer) != true && (notes[tag] as? FileNote.Paused)?.files?.map { it.ref } != still.map { it.ref }) {
                put(FileNote.Paused(computer, still, name), quietly = true)
            }
            if (parcels.known) known += computer
        }
        before = passing.files.values.flatMap { it.all }.associateTo(HashMap()) { it.ref to it.stage }
        notes.values.filter { note -> computers.none { it.id == note.computer } }.map { it.tag }.forEach(::take)
    }

    /** What the person reads of a question. How much of each file has passed changes all the time, and is no news. */
    private fun FileQuestion.asks() = Triple(files.map { it.ref to it.size }, metered, stopped)

    /** What the note with this tag tells of, unless the person has swiped it away since. */
    private inline fun <reified T : FileNote> hanging(tag: String, files: (T) -> List<Parcel>): List<Parcel> =
        (notes[tag] as? T)?.takeIf { tag in board.filesThere() }?.let(files).orEmpty()

    private fun put(note: FileNote, quietly: Boolean = false) {
        notes[note.tag] = note
        board.put(note, quietly)
    }

    private fun take(tag: String) {
        if (notes.remove(tag) != null || tag in left) {
            left -= tag
            board.takeFile(tag)
        }
    }

    /** Those of an earlier run of the app that tell of what is over: they are taken down when the person has looked. */
    private var left = board.filesThere()
}
