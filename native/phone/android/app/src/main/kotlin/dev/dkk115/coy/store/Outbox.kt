package dev.dkk115.coy.store

import dev.dkk115.coy.core.Cores
import dev.dkk115.coy.core.FileAct
import dev.dkk115.coy.core.FileRefusal
import dev.dkk115.coy.core.PromptFile
import dev.dkk115.coy.core.Refusal
import dev.dkk115.coy.core.RefusedException
import dev.dkk115.coy.core.RefusedFile
import dev.dkk115.coy.model.Content
import dev.dkk115.coy.model.Conversation
import dev.dkk115.coy.model.ModelChoice
import dev.dkk115.coy.model.Reading
import dev.dkk115.coy.model.SessionRef
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import kotlin.time.Duration.Companion.seconds

/** A message, or a new task with its first message, that the person has sent and that the conversation does not show yet. */
data class Outgoing(
    val id: String,
    val computer: String,
    /** The session it goes to; null for a new task until that has started. */
    val session: String?,
    /** For a new task: the folder it works in. */
    val folder: String?,
    val task: Boolean,
    val text: String,
    val at: Long,
    val state: State,
    /** What the computer knows the message by. It runs one name once, so this one can be sent as often as it takes. */
    val name: String,
    /** The files that it speaks of. It goes once all of them are there, since the agent would look for them at once. */
    val files: List<Piece> = emptyList(),
    val refusedFile: RefusedFile? = null,
    /** A task that must be opened before the message. Its operation id is saved before the first attempt. */
    val opening: String? = null,
    internal val withdrawn: Boolean = false,
    /** For a new task: what the person chose of these; null leaves it to the computer. */
    val model: ModelChoice? = null,
    val ultracode: Boolean? = null,
) {
    enum class State {
        /** There is no connection. It goes out by itself once there is one, and can be taken back until then. */
        Waiting,

        /** It is on its way. */
        Going,

        /** The computer has it. */
        Arrived,

        /** The computer did not take it. */
        Refused,

        /** Nobody can tell whether the computer has it. It is sent again, under its name, as soon as the computer is there. */
        Unsure,
    }

    val ref: SessionRef? get() = session?.let { SessionRef(computer, it) }

    val awaitsFiles: Boolean get() =
        state == State.Waiting &&
            files.any {
                if (it.inside == null) !it.landed else it.inside.state == Inside.State.Preparing
            }

    /** It is for the person to say what happens with it. */
    val stuck: Boolean get() = state == State.Refused || state == State.Unsure
}

/**
 * What the person has sent, until the conversation shows it. It is on disk, so that a word that was typed outlives the app.
 *
 * A message is given to a connection only while that stands, so what waits here can be taken back and has not run. Its name is on disk before
 * it goes: one that had been given away when the app was ended goes out once more under that name, and runs once.
 */
class Outbox(
    private val file: File,
    private val cores: Cores,
    private val scope: CoroutineScope,
    private val now: () -> Long = System::currentTimeMillis,
    private val disk: CoroutineDispatcher = Dispatchers.IO.limitedParallelism(1),
    private val porter: Porter? = null,
    private val uuid: () -> UUID = UUID::randomUUID,
) {
    private var written: List<Outgoing>? = null
    private val retiring = ConcurrentHashMap<String, Outgoing>()
    private val box =
        MutableStateFlow(
            read().filterNot {
                if (it.withdrawn) retiring[it.id] = it
                it.withdrawn
            },
        )
    val all: StateFlow<List<Outgoing>> = box.asStateFlow()

    private val jobs = ConcurrentHashMap<String, Job>()

    /** Messages to one session go out in the order they were written in. */
    private val turns = ConcurrentHashMap<SessionRef, Mutex>()

    init {
        scope.launch { box.collect { saved() } }
        retiring.values.forEach(::retire)
        // Where a file has landed is known for good, whatever the computer forgets.
        scope.launch { cores.files.collect { now -> box.update { all -> all.map { one -> one.copy(files = one.files.seen(now[one.computer])) } } } }
        box.value.filter { it.state == Outgoing.State.Waiting || it.state == Outgoing.State.Unsure }.forEach(::carry)
    }

    /** Sends a message, now or when there is a connection and all of its [files] are there. */
    fun send(ref: SessionRef, text: String, files: List<Piece> = emptyList()): String = put(ref.computer, ref.session, null, text, files, null, null)

    /** Starts a task, now or when there is a connection and all that goes with it is ready. */
    fun start(
        computer: String,
        folder: String?,
        text: String,
        files: List<Piece> = emptyList(),
        model: ModelChoice? = null,
        ultracode: Boolean? = null,
    ): String = put(computer, null, folder, text, files, model, ultracode)

    private fun put(computer: String, session: String?, folder: String?, text: String, files: List<Piece>, model: ModelChoice?, ultracode: Boolean?): String {
        val one =
            Outgoing(
                newName(),
                computer,
                session,
                folder,
                session == null,
                text,
                now(),
                Outgoing.State.Waiting,
                name = newName(),
                files.limited().seen(cores.files.value[computer]),
                model = model,
                ultracode = ultracode,
            )
        box.update { it + one }
        carry(one)
        return one.id
    }

    private fun newName() = uuid().toString()

    /**
     * Sends once more, at once. What was refused has not run and is another message now: the computer would answer the old name as it did
     * before. What may have arrived keeps its name.
     */
    fun again(id: String) {
        val one = box.value.find { it.id == id && it.stuck } ?: return
        val next = if (one.state == Outgoing.State.Refused) one.copy(name = newName(), state = Outgoing.State.Waiting, at = now(), refusedFile = null) else one
        change(id) { next }
        jobs.remove(id)?.cancel()
        carry(next)
    }

    /** Takes a message out that has not gone, and answers its text; null when it is too late for that. [files] gets those it spoke of. */
    fun takeBack(id: String, files: (List<Piece>) -> Unit = {}): String? {
        var taken: Outgoing? = null
        box.update { all ->
            val one = all.find { it.id == id && (it.stuck || it.state == Outgoing.State.Waiting) }
            taken = one
            if (one == null) all else all - one
        }
        val one = taken ?: return null
        jobs.remove(id)?.cancel()
        val emptyTask = one.opening != null && one.state != Outgoing.State.Unsure && (one.session != null || one.state != Outgoing.State.Refused)
        if (emptyTask) {
            val back = one.copy(withdrawn = true, files = one.files.filter { it.inside == null })
            retiring[id] = back
            retire(back)
        }
        if (one.files.isNotEmpty()) {
            files(
                one.files.map {
                    if (emptyTask && it.source != null) it.copy(id = randomId(), landed = false) else it
                },
            )
        }
        return one.text
    }

    /** A cancelled opening may still succeed on the computer. Rejoin it by name, even after a restart. */
    private fun retire(one: Outgoing) {
        scope.launch {
            saved()
            while (retiring.containsKey(one.id)) {
                try {
                    if (one.ref == null) cores.computers.first { all -> all.any { it.id == one.computer && it.there } }
                    if (!retiring.containsKey(one.id)) break
                    val ref = one.ref ?: cores.openTask(one.computer, one.folder, requireNotNull(one.opening), one.model, one.ultracode)
                    cores.filesOpen(ref.computer)
                    val moving = one.files.filterNot { it.landed }.map { it.ref(ref) }
                    if (porter != null) porter.act(moving, FileAct.Cancel) else cores.act(moving, FileAct.Cancel)
                    cores.computers.first { all -> all.any { it.id == one.computer && it.there } }
                    if (retiring.containsKey(one.id)) cores.archive(ref)
                    break
                } catch (failure: RefusedException) {
                    if (failure.why == Refusal.Refused) break
                    delay(FIRST_PAUSE)
                }
            }
            retiring.remove(one.id)
            saved()
        }
    }

    internal fun prepared(piece: Piece) = box.update { all ->
        all.map { one -> if (one.files.any { it.id == piece.id }) one.copy(files = one.files.updated(piece)) else one }
    }

    /** Sends a message without the files that are [lost]. It still waits for those that are on their way. */
    fun withoutFiles(id: String, lost: (Piece) -> Boolean) = change(id) { copy(files = files.filter { it.inside != null || it.landed || !lost(it) }) }

    /** Nothing goes to a computer that is not known any more. */
    fun forget(computer: String) {
        if (retiring.entries.removeIf { it.value.computer == computer }) scope.launch { saved() }
        val gone = box.value.filter { it.computer == computer }
        box.update { all -> all - gone.toSet() }
        gone.forEach { jobs.remove(it.id)?.cancel() }
    }

    /** Whoever had to know that this task has started knows it. */
    fun done(id: String) = box.update { all -> all.filterNot { it.id == id && it.state == Outgoing.State.Arrived } }

    /** Forgets what the conversation shows by itself. */
    fun saw(conversation: Conversation) {
        if (conversation.state != Reading.Open) return
        val open = unseen(box.value, conversation).mapTo(HashSet()) { it.id }
        val seen = box.value.filter { it.ref == conversation.ref && !it.task && it.id !in open }
        if (seen.isEmpty()) return
        box.update { all -> all.filterNot { one -> seen.any { it.id == one.id } } }
        // It has arrived, whatever came of the answer to it.
        seen.forEach { jobs.remove(it.id)?.cancel() }
    }

    private fun change(id: String, how: Outgoing.() -> Outgoing) = box.update { all -> all.map { if (it.id == id) it.how() else it } }

    private fun carry(one: Outgoing) {
        val job =
            scope.launch(start = CoroutineStart.LAZY) {
                if (one.task && (one.opening != null || one.files.any { it.inside == null })) {
                    if (!open(one)) return@launch
                }
                // Before its turn: what is written meanwhile need not wait for a film.
                box.first { all -> all.none { it.id == one.id && it.awaitsFiles } }
                val turn = one.ref?.let { turns.getOrPut(it, ::Mutex) } ?: Mutex()
                turn.withLock {
                    var pause = FIRST_PAUSE
                    while (true) {
                        cores.computers.first { all -> all.any { it.id == one.computer && it.there } }
                        change(one.id) { copy(state = Outgoing.State.Going) }
                        // Its name has to be known before it goes: an app that is ended now must send it under the same.
                        // On a full disk it still goes out from memory.
                        saved()
                        val state = deliver(one)
                        if (state != Outgoing.State.Waiting && state != Outgoing.State.Unsure) break
                        // Lost with the connection, which says itself when it is back. One that is there and does not answer is given time.
                        if (state == Outgoing.State.Unsure) {
                            delay(pause)
                            pause = (pause * 2).coerceAtMost(LONGEST_PAUSE)
                        }
                    }
                }
            }
        jobs[one.id] = job
        job.invokeOnCompletion { jobs.remove(one.id, job) }
        job.start()
    }

    private fun openingName(): String {
        val random = uuid()
        val high = (now() shl 16) or 0x7000L or (random.mostSignificantBits and 0xfffL)
        return UUID(high, random.leastSignificantBits).toString()
    }

    private suspend fun open(one: Outgoing): Boolean {
        var ref = one.ref
        if (ref != null && one.awaitsFiles) {
            cores.computers.first { all -> all.any { it.id == one.computer && it.there } }
            // On restart the library may already have the transfer, including its final name.
            cores.files.first { it[one.computer]?.known == true }
        }
        while (ref == null) {
            cores.computers.first { all -> all.any { it.id == one.computer && it.there } }
            val name = one.opening ?: box.value.find { it.id == one.id }?.opening ?: openingName()
            change(one.id) { copy(opening = name) }
            if (!saved()) return refused(one.id)
            try {
                ref = cores.openTask(one.computer, one.folder, name, one.model, one.ultracode)
                change(one.id) { copy(session = ref.session) }
                if (!saved()) return refused(one.id)
            } catch (failure: RefusedException) {
                if (failure.why == Refusal.Refused || failure.why == Refusal.Closed) return refused(one.id)
                delay(FIRST_PAUSE)
            }
        }
        val current = box.value.find { it.id == one.id } ?: return false
        if (current.awaitsFiles) porter?.offer(ref, current.files.seen(cores.files.value[one.computer]))
        return true
    }

    private fun refused(id: String): Boolean {
        change(id) { copy(state = Outgoing.State.Refused) }
        return false
    }

    private suspend fun deliver(it: Outgoing): Outgoing.State {
        val one = box.value.find { now -> now.id == it.id } ?: return Outgoing.State.Refused
        val pictures =
            one.files.mapNotNull { piece ->
                piece.inside?.takeIf { it.state == Inside.State.Ready }?.let { PromptFile(it.path, piece.name, it.mime) }
            }
        val text = textWith(one.text, one.files)
        try {
            val ref = one.ref
            if (ref == null) {
                val started = cores.startTask(one.computer, one.folder, one.name, text, pictures, one.model, one.ultracode)
                change(one.id) { copy(session = started.session, state = Outgoing.State.Arrived) }
            } else {
                cores.send(ref, one.name, text, pictures)
                change(one.id) { copy(state = Outgoing.State.Arrived) }
            }
            return Outgoing.State.Arrived
        } catch (refused: RefusedException) {
            val state =
                when (refused.why) {
                    Refusal.Lost -> Outgoing.State.Waiting
                    Refusal.Unsure -> Outgoing.State.Unsure
                    Refusal.Closed, Refusal.Refused -> Outgoing.State.Refused
                }
            change(one.id) { copy(state = state, refusedFile = refused.file) }
            return state
        }
    }

    private fun read(): List<Outgoing> = try {
        if (file.exists()) JSONArray(file.readText()).let { all -> List(all.length()) { all.getJSONObject(it).outgoing() } } else emptyList()
    } catch (_: IOException) {
        emptyList()
    } catch (_: JSONException) {
        emptyList()
    }

    internal suspend fun saved() = withContext(disk) { write() }

    @Synchronized
    private fun write(): Boolean {
        val kept = box.value.filter { it.state != Outgoing.State.Arrived } + retiring.values
        if (written == kept) return true
        return try {
            if (kept.isEmpty()) {
                if (file.exists() && !file.delete()) return false
            } else {
                file.replaceWith(JSONArray(kept.map { it.json() }).toString())
            }
            written = kept
            true
        } catch (_: IOException) {
            false
        }
    }

    private fun Outgoing.json() = JSONObject()
        .put("id", id)
        .put("computer", computer)
        .put("session", session)
        .put("folder", folder)
        .put("task", task)
        .put("text", text)
        .put("at", at)
        .put("name", name)
        .put("waiting", state == Outgoing.State.Waiting)
        .put("refused", state == Outgoing.State.Refused)
        .put("files", files.json())
        .put("opening", opening)
        .put("withdrawn", withdrawn)
        .put("model", model?.json())
        .put("ultracode", ultracode)
        .put("badFile", refusedFile?.name)
        .put("reason", refusedFile?.why?.name)

    private fun JSONObject.outgoing(): Outgoing {
        fun text(name: String) = if (isNull(name)) null else getString(name)
        return Outgoing(
            id = getString("id"),
            computer = getString("computer"),
            session = text("session"),
            folder = text("folder"),
            task = getBoolean("task"),
            text = getString("text"),
            at = getLong("at"),
            state =
                when {
                    getBoolean("waiting") -> Outgoing.State.Waiting
                    getBoolean("refused") -> Outgoing.State.Refused
                    else -> Outgoing.State.Unsure
                },
            name = text("name") ?: getString("id"),
            files = optJSONArray("files")?.pieces().orEmpty(),
            opening = text("opening"),
            withdrawn = optBoolean("withdrawn"),
            model = optJSONObject("model")?.modelChoice(),
            ultracode = if (isNull("ultracode")) null else optBoolean("ultracode"),
            refusedFile = FileRefusal.entries.find { it.name == text("reason") }?.let { RefusedFile(optString("badFile"), it) },
        )
    }

    private companion object {
        val FIRST_PAUSE = 3.seconds
        val LONGEST_PAUSE = 60.seconds
    }
}

/** The names of the messages that a conversation shows, those that wait among them. */
private fun namesIn(conversation: Conversation): Set<String> =
    conversation.rows.flatMapTo(HashSet()) { (it.content as? Content.Person)?.sentAs.orEmpty() } + conversation.about?.waiting.orEmpty().map { it.name }

/** The messages to a conversation that it does not show by itself. */
fun unseen(all: List<Outgoing>, conversation: Conversation): List<Outgoing> {
    val mine = all.filter { it.ref == conversation.ref }
    if (mine.isEmpty()) return mine
    val names = namesIn(conversation)
    return mine.filter { it.name !in names }
}
