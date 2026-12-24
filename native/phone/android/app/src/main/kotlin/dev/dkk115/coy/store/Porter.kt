package dev.dkk115.coy.store

import android.content.SharedPreferences
import android.net.Uri
import androidx.core.content.edit
import dev.dkk115.coy.core.Cores
import dev.dkk115.coy.core.FileAct
import dev.dkk115.coy.core.Handed
import dev.dkk115.coy.core.NewFile
import dev.dkk115.coy.core.Sources
import dev.dkk115.coy.model.Asking
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.FileQuestion
import dev.dkk115.coy.model.FileRef
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.Net
import dev.dkk115.coy.model.Pace
import dev.dkk115.coy.model.Parcel
import dev.dkk115.coy.model.Parcels
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.Stage
import dev.dkk115.coy.model.Traffic
import dev.dkk115.coy.model.Turn
import dev.dkk115.coy.model.Word
import dev.dkk115.coy.model.leaveFor
import dev.dkk115.coy.model.questionsOf
import dev.dkk115.coy.model.trafficOf
import dev.dkk115.coy.model.turnOf
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import java.security.SecureRandom
import kotlin.time.Duration.Companion.seconds

/** 16 random bytes: whoever knows them could ask for the file. */
private fun randomId() = ByteArray(16).also(SecureRandom()::nextBytes).joinToString("") { "%02x".format(it) }

/** What the person says to a [FileQuestion]. */
enum class Reply {
    /** Now, over whatever the phone is connected with. */
    Now,
    OnWifi,
    No,
}

/** Where a file goes: into the folder of a conversation, or into the computer's downloads. */
data class Destination(val computer: String, val session: SessionRef?)

/** Everything there is to know of the files at one moment, for whoever shows them. */
data class Passing(
    val files: Map<String, Parcels> = emptyMap(),
    val asking: Asking = Asking.OnMobile,
    val net: Net = Net.None,
    val words: Map<String, Word> = emptyMap(),
    /** The ids of those that are not to be shown any more. */
    val hidden: Set<String> = emptySet(),
    /** The ids of those that the app is getting ready to be sent, each with its computer. */
    val ready: Map<String, String> = emptyMap(),
) {
    val questions: List<FileQuestion> by lazy { questionsOf(files, asking, net, words) }
    val traffic: List<Traffic> by lazy { trafficOf(files, asking, net, words) }

    fun turn(file: Parcel): Turn = turnOf(file, asking, net, words)

    /** Those that move now, or would if their turn had come. */
    val moving: List<Parcel> by lazy {
        val leave = leaveFor(asking, net, words)
        files.values.flatMap { it.all }.filter { (it.stage == Stage.Waiting || it.stage == Stage.Moving) && leave.lets(it) }
    }

    /** Some file is to go over Wi-Fi alone, whether there is any now or not. */
    val wantsWifi: Boolean by lazy {
        val held = setOf(Stage.Paused, Stage.Done, Stage.Refused, Stage.Cancelled, Stage.Failed)
        val stages = files.values.flatMap { it.all }.associate { it.ref.id to it.stage }
        // The app may have been started for such a file. Then no computer has told of it yet, and it is wanted all the same.
        asking != Asking.Never && words.any { (id, word) -> word == Word.WifiOnly && stages[id] !in held }
    }
}

/**
 * Sees to the files that pass: says which may move, takes those that need no question, and gets those ready that are to be sent. What it goes
 * by are the setting, the network, and what the person has said ([leaveFor], [turnOf]).
 */
class Porter(
    private val cores: Cores,
    private val sources: Sources,
    private val kept: SharedPreferences,
    private val net: StateFlow<Net>,
    private val scope: CoroutineScope,
    /** Comes back once the computers are known: a share may be what the app was started for. */
    private val started: suspend () -> Unit = {},
    private val now: () -> Long = System::currentTimeMillis,
    private val newId: () -> String = ::randomId,
    private val disk: CoroutineDispatcher = Dispatchers.IO.limitedParallelism(1),
) {
    private val asked = MutableStateFlow(Asking.entries.find { it.name == kept.getString(ASKING, null) } ?: Asking.OnMobile)

    /** The setting. */
    val asking: StateFlow<Asking> = asked.asStateFlow()

    private val words =
        MutableStateFlow(
            kept.getStringSet(ANYWHERE, null).orEmpty().associateWith { Word.Anywhere } +
                kept.getStringSet(WIFI, null).orEmpty().associateWith { Word.WifiOnly },
        )
    private val hidden = MutableStateFlow(kept.getStringSet(HIDDEN, null).orEmpty().toSet())

    /** What is read where another app has it: the address by the id of the file. */
    private val read = MutableStateFlow(kept.getStringSet(READ, null).orEmpty().associate { it.substringBefore(' ') to it.substringAfter(' ') })

    /** Those of them that can be read only for as long as the service holds the share. */
    private val lent = MutableStateFlow(kept.getStringSet(LENT, null).orEmpty().toSet())

    private val readying = MutableStateFlow<Map<String, String>>(emptyMap())

    /** As they can be by what is known of the computers, whatever was last heard of the files. */
    private val files: StateFlow<Map<String, Parcels>> =
        combine(cores.files, cores.computers) { files, computers -> settled(files, computers) }
            .stateIn(scope, SharingStarted.Eagerly, settled(cores.files.value, cores.computers.value))

    private fun settled(files: Map<String, Parcels>, computers: List<Computer>): Map<String, Parcels> {
        val links = computers.associate { it.id to it.link }
        return files.mapValues { (computer, parcels) ->
            when {
                links[computer] is Link.Online || parcels.all.all { it.isOver } -> parcels

                // Nothing goes on with one that is not tried any more.
                links[computer] is Link.Ended -> parcels.copy(all = parcels.all.filter { it.isOver })

                // Nothing moves at one that is away.
                else -> parcels.copy(all = parcels.all.map { if (it.stage == Stage.Moving) it.copy(stage = Stage.Waiting) else it })
            }
        }
    }

    val passing: StateFlow<Passing> =
        combine(combine(files, asked, net, ::Triple), words, hidden, readying) { (files, asking, net), words, hidden, ready ->
            Passing(files, asking, net, words, hidden, ready)
        }.stateIn(scope, SharingStarted.Eagerly, Passing(files.value, asked.value, net.value, words.value, hidden.value))

    private val paces = HashMap<FileRef, Pace>()
    private val speeds = MutableStateFlow<Map<FileRef, Long>>(emptyMap())

    /** Bytes in a second, of those whose speed is steady. */
    val steady: StateFlow<Map<FileRef, Long>> = speeds.asStateFlow()

    fun start() {
        scope.launch {
            passing.collect { all ->
                // First what may move: one that is taken here must not be held up by the rule from before.
                say()
                val taken = all.files.values.flatMap { it.all }.filter { it.stage == Stage.Offered && all.turn(it) == Turn.Take }
                if (taken.isNotEmpty()) cores.act(taken.map { it.ref }, FileAct.Accept)
                measure(all)
                tidy()
            }
        }
    }

    private fun say() = cores.letMove(leaveFor(asked.value, net.value, words.value))

    private fun measure(passing: Passing) {
        val moving = passing.files.values.flatMap { it.all }.filter { it.stage == Stage.Moving }
        val at = now()
        moving.forEach { paces.getOrPut(it.ref, ::Pace).look(at, it.held) }
        val refs = moving.mapTo(HashSet()) { it.ref }
        paces.keys.retainAll(refs)
        speeds.value = paces.mapNotNull { (ref, pace) -> pace.steady()?.let { ref to it } }.toMap()
    }

    /** Every computer has said what there is. Before that one that nobody has told of may wait for the computer that is still away. */
    private fun allTold(): Boolean {
        val files = cores.files.value
        return cores.computers.value.run { isNotEmpty() && all { files[it.id]?.known == true } }
    }

    /** Whether a file needs nothing any more that this phone keeps for it. */
    private fun goneNow(): (String) -> Boolean {
        // In this order: one that is not got ready any more is in the list by then.
        val ready = readying.value.keys
        val stages = cores.files.value.values.flatMap { it.all }.associateBy { it.ref.id }
        val all = allTold()
        return { id ->
            val file = stages[id]
            // One that failed may go on, and then the same holds for it.
            val over = if (file == null) all else file.isOver && !(file.stage == Stage.Failed && file.why?.mayGoOn == true)
            over && id !in ready
        }
    }

    /** Forgets what was said and kept for files that are over, or that no computer knows any more. */
    private fun tidy() {
        val gone = goneNow()
        words.update { all -> if (all.keys.any(gone)) all.filterKeys { !gone(it) } else all }
        val files = cores.files.value
        if (allTold()) {
            val there = files.values.flatMapTo(HashSet()) { parcels -> parcels.all.map { it.ref.id } }
            hidden.update { all -> if (there.containsAll(all)) all else all intersect there }
        }
        write()
        val read = read.value.keys.filter(gone).toSet()
        if (read.isNotEmpty()) {
            this.read.update { it - read }
            lent.update { it - read }
            keepRead()
        }
        // How far each is changes all the time. The disk is asked when another one is over.
        val over = files.values.flatMapTo(HashSet()) { parcels -> parcels.all.filter { it.isOver }.map { it.ref.id } }
        if (tidies || (read.isEmpty() && (copies == 0 || over == tidiedFor))) return
        tidies = true
        tidiedFor = over
        scope.launch {
            withContext(disk) {
                // Looked at anew: more may have been got ready until the disk had time for this.
                val over = goneNow()
                sources.copied().filter(over).forEach(sources::drop)
                copies = sources.copied().size
                if (read.isNotEmpty()) sources.release(this@Porter.read.value.values.toSet())
            }
            tidies = false
        }
    }

    private var tidies = false
    private var tidiedFor: Set<String>? = null

    /** How many files lie copied; less than none before somebody has counted them. */
    @Volatile private var copies = -1

    private var written: Pair<Map<String, Word>, Set<String>>? = null

    private fun write() {
        val next = words.value to hidden.value
        if (written == next) return
        written = next
        kept.edit {
            putStringSet(ANYWHERE, words.value.filterValues { it == Word.Anywhere }.keys)
            putStringSet(WIFI, words.value.filterValues { it == Word.WifiOnly }.keys)
            putStringSet(HIDDEN, hidden.value)
        }
    }

    private fun keepRead() = kept.edit {
        putStringSet(READ, read.value.mapTo(HashSet()) { (id, at) -> "$id $at" })
        putStringSet(LENT, lent.value)
    }

    fun ask(asking: Asking) {
        asked.value = asking
        kept.edit { putString(ASKING, asking.name) }
        say()
    }

    /** The person has answered for these files, which are those they saw and no others. */
    fun answer(files: List<FileRef>, reply: Reply) {
        val byRef = cores.files.value
        // An answer in a notification may come before the computers have told anything. What was asked about was offered then, or was going.
        val known = files.associateWith { ref -> byRef[ref.computer]?.all?.find { it.ref == ref } }
        when (reply) {
            Reply.No -> {
                val (offered, going) = files.partition { known[it].let { file -> file == null || file.stage == Stage.Offered } }
                cores.act(offered, FileAct.Refuse)
                cores.act(going, FileAct.Cancel)
            }

            Reply.Now, Reply.OnWifi -> {
                if (reply == Reply.OnWifi || net.value != Net.Free) {
                    // Whatever has a word is taken as soon as it is seen to be offered ([turnOf]), also when this comes before the list does.
                    words.update { all -> all + files.map { it.id to if (reply == Reply.OnWifi) Word.WifiOnly else Word.Anywhere } }
                    write()
                } else {
                    // On Wi-Fi nothing was said about mobile data, and the question comes when it falls back to that.
                    cores.act(files.filter { known[it]?.stage != Stage.Moving }, FileAct.Accept)
                }
            }
        }
    }

    /** One that waits for Wi-Fi goes at once after all. */
    fun goNow(file: FileRef) = answer(listOf(file), Reply.Now)

    fun act(files: List<FileRef>, act: FileAct) {
        // Whoever goes on with one by hand sees what it goes over.
        if (act == FileAct.Resume && net.value == Net.Metered) {
            words.update { all -> all + files.map { it.id to Word.Anywhere } }
            write()
            say()
        }
        cores.act(files, act)
    }

    /** Takes files off the list. They stay where they are. */
    fun hide(files: List<FileRef>) {
        hidden.update { all -> all + files.map { it.id } }
        write()
    }

    /**
     * A computer is about to be removed, and what was to go there with it. After the last one nobody is left who could say what else is kept
     * for nothing.
     */
    fun forget(computer: String) {
        val told = cores.files.value[computer]?.all.orEmpty().map { it.ref.id }
        val its = (told + readying.value.filterValues { it == computer }.keys).toSet()
        val last = cores.computers.value.none { it.id != computer }

        fun goes(id: String) = last || id in its
        readying.update { all -> all.filterKeys { !goes(it) } }
        words.update { all -> all.filterKeys { !goes(it) } }
        hidden.update { all -> all.filterTo(HashSet()) { !goes(it) } }
        write()
        read.update { all -> all.filterKeys { !goes(it) } }
        lent.update { all -> all.filterTo(HashSet()) { !goes(it) } }
        keepRead()
        scope.launch(disk) {
            sources.copied().filter(::goes).forEach(sources::drop)
            sources.release(read.value.values.toSet())
        }
    }

    // What is sent.

    /** Some file of a share that is still held goes on waiting. */
    fun borrows(passing: Passing): Boolean {
        val lent = lent.value
        return lent.isNotEmpty() && passing.files.values.any { parcels -> parcels.all.any { it.isGoing && it.ref.id in lent } }
    }

    /**
     * Sends files, and answers at once what a message can speak of them by. [names]: what is known of their names by now. Each is got ready in
     * its turn: there may be thousands, and the phone needs a moment for each. [onReady]: all of them can be read from now on.
     *
     * The person has seen what they go over, so they may go over mobile data when that is all there is now.
     */
    fun send(to: Destination, files: List<Uri>, names: Map<Uri, Handed> = emptyMap(), share: Boolean = true, onReady: () -> Unit = {}): List<Piece> {
        val each = files.map { it to newId() }
        val ids = each.map { it.second }
        readying.update { all -> all + ids.associateWith { to.computer } }
        if (net.value != Net.Free) {
            words.update { all -> all + ids.associateWith { Word.Anywhere } }
            write()
            say()
        }
        scope.launch {
            started()
            val handed = withContext(disk) { each.map { (at, id) -> (names[at] ?: sources.look(at)) to id } }
            val copy = share && withContext(disk) { Sources.copies(handed.map { it.first.size }, sources.room()) }
            for (some in handed.chunked(AT_A_TIME)) {
                val new =
                    withContext(disk) {
                        some.map { (file, id) ->
                            val source = sources.take(file, id, copy)
                            if (source.reference == file.at.toString()) read.update { it + (id to source.reference) }
                            if (source.borrowed) lent.update { it + id }
                            NewFile(id, source.reference, file.name, to.session?.session)
                        }
                    }
                keepRead()
                copies = copies.coerceAtLeast(0) + 1
                // What cannot be sent at all is not in any list. The message that speaks of it says so.
                if (cores.sendFiles(to.computer, new)) {
                    val sent = new.map { it.id }
                    withTimeoutOrNull(SEEN_WITHIN) {
                        cores.files.first { all -> all[to.computer]?.all?.mapTo(HashSet()) { it.ref.id }?.containsAll(sent) == true }
                    }
                }
                readying.update { it - some.mapTo(HashSet()) { (_, id) -> id } }
            }
            onReady()
        }
        return each.map { (at, id) -> Piece(id, names[at]?.name ?: at.lastPathSegment.orEmpty()) }
    }

    private companion object {
        const val ASKING = "asking"
        const val ANYWHERE = "anywhere"
        const val WIFI = "wifi"
        const val HIDDEN = "hidden"
        const val READ = "read"
        const val LENT = "lent"
        const val AT_A_TIME = 50
        val SEEN_WITHIN = 10.seconds
    }
}
