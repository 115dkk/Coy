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
import dev.dkk115.coy.model.End
import dev.dkk115.coy.model.FileQuestion
import dev.dkk115.coy.model.FileRef
import dev.dkk115.coy.model.Hitch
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
import kotlinx.coroutines.async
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
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

/** 16 random bytes: whoever knows them could ask for the file. */
internal fun randomId() = ByteArray(16).also(SecureRandom()::nextBytes).joinToString("") { "%02x".format(it) }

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
    /** Where other apps are asked. One that never answers keeps a thread of these. */
    private val others: CoroutineDispatcher = Dispatchers.IO,
    /** How long one may take for an answer, or for the next bytes of a file that is copied. */
    private val patience: Duration = 20.seconds,
    /** Told of files that could not even be got ready to go to a computer. */
    private val onLost: (String, List<Parcel>) -> Unit = { _, _ -> },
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

    // A task draft may need the picker grant long before there is a session or a transfer.
    @Volatile private var reserved = emptySet<String>()

    internal fun reserve(uris: Set<String>) {
        if (uris == reserved) return
        val before = reserved
        reserved = uris
        scope.launch(disk) {
            (uris - before).forEach { sources.keep(Uri.parse(it)) }
            if (!uris.containsAll(before)) release()
        }
    }

    private fun release() = sources.release(read.value.values.toSet() + reserved)

    internal suspend fun nameOf(at: Uri) = looked(at, HashSet()).name

    internal fun picked(at: Uri, metered: Boolean) = Piece(newId(), Sources.unasked(at).name, source = at.toString(), metered = metered)

    internal suspend fun offer(ref: SessionRef, pieces: List<Piece>) {
        cores.filesOpen(ref.computer)
        val known = cores.files.value[ref.computer]?.all.orEmpty().mapTo(HashSet()) { it.ref.id }
        pieces
            .filter { !it.landed && it.source != null && it.id !in known && it.id !in readying.value }
            .groupBy { it.metered }
            .forEach { (metered, batch) ->
                send(Destination(ref.computer, ref), batch.map { Uri.parse(it.source) }, share = false, metered = metered, ids = batch.map { it.id })
            }
    }

    private val readying = MutableStateFlow<Map<String, String>>(emptyMap())

    /** Those that the person took back while they were got ready. */
    private val takenBack = HashSet<String>()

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

    /** The network is another one. What may go over it has to be said before anything does. */
    fun heed() = say()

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
        // How far each is changes all the time. The disk is asked when another one is done with. A small file can be over before it counts as
        // got ready, and is then still held.
        val over = files.values.flatMapTo(HashSet()) { parcels -> parcels.all.map { it.ref.id }.filter(gone) }
        if (read.isEmpty() && (copies == 0 || over == tidiedFor)) return
        if (tidies) {
            // The last file may be over by now, and then nobody would ask again.
            askedAgain = true
            return
        }
        tidies = true
        tidiedFor = over
        scope.launch {
            withContext(disk) {
                // Looked at anew: more may have been got ready until the disk had time for this.
                val over = goneNow()
                sources.copied().filter(over).forEach(sources::drop)
                copies = sources.copied().size
                if (read.isNotEmpty()) release()
            }
            tidies = false
            if (askedAgain) {
                askedAgain = false
                tidy()
            }
        }
    }

    private var tidies = false
    private var askedAgain = false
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

    /** Before an update, wait for the phone to save the permissions and choices that go with the transfers. */
    internal suspend fun keep(): Boolean {
        write()
        keepRead()
        return withContext(disk) { kept.edit().commit() }
    }

    fun ask(asking: Asking) {
        asked.value = asking
        kept.edit { putString(ASKING, asking.name) }
        say()
    }

    /**
     * The person has answered for these files, which are those they saw and no others. [metered]: the question said that it is about mobile data.
     * An answer to any other is no word about that, whatever the phone is connected over by now: a notification may be hours old.
     */
    fun answer(files: List<FileRef>, reply: Reply, metered: Boolean) {
        val byRef = cores.files.value
        heardNow(files)
        // An answer in a notification may come before the computers have told anything.
        val known = files.associateWith { ref -> byRef[ref.computer]?.all?.find { it.ref == ref } }
        when (reply) {
            Reply.No -> {
                // Whether one that nobody has told of yet was offered or on its way: to cancel it ends it either way.
                val (offered, going) = files.partition { known[it]?.stage == Stage.Offered }
                cores.act(offered, FileAct.Refuse)
                cores.act(going, FileAct.Cancel)
            }

            Reply.Now, Reply.OnWifi -> {
                if (reply == Reply.OnWifi || (metered && net.value != Net.Free)) {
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
    fun goNow(file: FileRef) = answer(listOf(file), Reply.Now, metered = true)

    /** To go on with one is no word about mobile data either. The question comes, and says how much is left. */
    fun act(files: List<FileRef>, act: FileAct) {
        heardNow(files)
        val back = if (act == FileAct.Cancel) takeBack { id -> files.any { it.id == id } } else emptySet()
        cores.act(files.filter { it.id !in back }, act)
    }

    /** When the person last said something about the files of each computer. */
    private val said = HashMap<String, Long>()

    private fun heardNow(files: List<FileRef>) = files.forEach { said[it.computer] = now() }

    /** The computers that may not have heard yet what the person said about files in the last [ms]. */
    fun telling(ms: Long): Set<String> = said
        .filterKeys { computer ->
            val ago = now() - said.getValue(computer)
            val files = cores.files.value[computer]
            // The list says a moment later that something is still to be told.
            ago < TOLD_WITHIN_MS || (ago < ms && (files?.known != true || files.all.any { !it.told }))
        }.keys

    /** What is still got ready no computer has heard of, and it is not sent at all. Answers which those are. */
    private fun takeBack(which: (String) -> Boolean): Set<String> {
        val back = readying.value.keys.filter(which).toSet()
        takenBack += back
        readying.update { it - back }
        return back
    }

    /** The person wants none of those that are still got ready to go to [computer]. Answers which those were. */
    fun giveUpReadying(computer: String): Set<String> {
        val its = readying.value.filterValues { it == computer }.keys
        return takeBack { it in its }
    }

    /** Takes files off the list. They stay where they are, and one that failed is given up: it could go on by itself otherwise. */
    fun hide(files: List<FileRef>) {
        hidden.update { all -> all + files.map { it.id } }
        write()
        val failed = cores.files.value.values.flatMap { it.all }.filter { it.stage == Stage.Failed }.mapTo(HashSet()) { it.ref }
        act(files.filter { it in failed }, FileAct.Cancel)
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
        takeBack(::goes)
        words.update { all -> all.filterKeys { !goes(it) } }
        hidden.update { all -> all.filterTo(HashSet()) { !goes(it) } }
        write()
        read.update { all -> all.filterKeys { !goes(it) } }
        lent.update { all -> all.filterTo(HashSet()) { !goes(it) } }
        keepRead()
        scope.launch(disk) {
            sources.copied().filter(::goes).forEach(sources::drop)
            release()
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
     * its turn: there may be thousands, and the phone needs a moment for each.
     *
     * [metered]: the person was told that they go over mobile data, and they do when there is nothing else now. Without that they ask first.
     */
    fun send(
        to: Destination,
        files: List<Uri>,
        names: Map<Uri, Handed> = emptyMap(),
        share: Boolean,
        metered: Boolean,
        ids: List<String> = files.map { newId() },
    ): List<Piece> {
        val each = files.zip(ids)
        readying.update { all -> all + ids.associateWith { to.computer } }
        said[to.computer] = now()
        if (metered && net.value != Net.Free) {
            words.update { all -> all + ids.associateWith { Word.Anywhere } }
            write()
            say()
        }
        scope.launch {
            started()
            val silent = HashSet<String?>()
            val handed = each.map { (at, id) -> (names[at] ?: looked(at, silent)) to id }
            val copy = share && withContext(disk) { Sources.copies(handed.map { it.first.size }, sources.room()) }
            for (some in handed.chunked(AT_A_TIME)) {
                val new =
                    some.filter { (_, id) -> id !in takenBack }.map { (file, id) ->
                        NewFile(id, taken(file, id, copy, silent), file.name, to.session?.session)
                    }
                keepRead()
                copies = copies.coerceAtLeast(0) + 1
                handOver(to, new.filter { it.id !in takenBack })
                val all = some.mapTo(HashSet()) { (_, id) -> id }
                readying.update { it - all }
                val back = takenBack intersect all
                if (back.isNotEmpty()) withContext(disk) { back.forEach(sources::drop) }
                takenBack -= all
            }
        }
        return each.map { (at, id) -> Piece(id, names[at]?.name.orEmpty()) }
    }

    /** Gives files to the computer's connection, and comes back when they are in the list. */
    private suspend fun handOver(to: Destination, files: List<NewFile>) {
        if (files.isEmpty()) return
        val ids = files.map { it.id }
        if (cores.sendFiles(to.computer, files)) {
            withTimeoutOrNull(SEEN_WITHIN) {
                cores.files.first { all -> all[to.computer]?.all?.mapTo(HashSet()) { it.ref.id }?.containsAll(ids) == true }
            }
            // Until this moment nobody could be told that one is not wanted.
            cores.act(ids.filter { it in takenBack }.map { FileRef(to.computer, it) }, FileAct.Cancel)
            return
        }
        // It is in no list, and nobody would ever hear of it again.
        val why =
            when ((cores.computers.value.find { it.id == to.computer } ?: return).link.let { (it as? Link.Ended)?.why }) {
                End.Removed -> Hitch.PhoneRemoved
                is End.ComputerTooOld -> Hitch.TooOld
                else -> Hitch.Protocol
            }
        fun lost(file: NewFile) =
            Parcel(FileRef(to.computer, file.id), comes = false, file.name, size = null, session = to.session, stage = Stage.Failed, why = why, at = now())
        onLost(to.computer, files.map(::lost))
        takenBack += ids
    }

    /** What another app says of a file. [silent]: the apps that did not answer in time, of which nothing more is asked. */
    private suspend fun looked(at: Uri, silent: MutableSet<String?>): Handed {
        val said = if (at.authority in silent) null else answered { sources.look(at) }
        if (said == null) silent += at.authority
        return said ?: Sources.unasked(at)
    }

    /** Gets a file ready, and answers what it goes by. One of an app that does not answer is lent, and the library waits for it. */
    private suspend fun taken(file: Handed, id: String, copy: Boolean, silent: MutableSet<String?>): String {
        val address = file.at.toString()
        // Noted before the phone is asked to keep the right to it: what nobody wants is given back.
        read.update { it + (id to address) }
        val source = if (file.at.authority in silent) null else answered({ sources.held(id) }) { sources.take(file, id, copy) }
        if (source == null) silent += file.at.authority
        if (source != null && source.reference != address) read.update { it - id }
        if (source?.borrowed != false) lent.update { it + id }
        return source?.reference ?: address
    }

    /** What comes of a question to another app. Null when it does not answer, and [passed] says that nothing comes of it either. */
    private suspend fun <T : Any> answered(passed: () -> Long = { 0 }, ask: () -> T): T? {
        val answer = scope.async(others) { ask() }
        var before = 0L
        while (true) {
            withTimeoutOrNull(patience) { answer.await() }?.let { return it }
            val now = passed()
            if (now <= before) return null
            before = now
        }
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
        const val TOLD_WITHIN_MS = 5_000L
    }
}
