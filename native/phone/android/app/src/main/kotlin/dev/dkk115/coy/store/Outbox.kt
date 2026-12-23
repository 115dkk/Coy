package dev.dkk115.coy.store

import dev.dkk115.coy.core.Cores
import dev.dkk115.coy.core.Refusal
import dev.dkk115.coy.core.RefusedException
import dev.dkk115.coy.model.Content
import dev.dkk115.coy.model.Conversation
import dev.dkk115.coy.model.Reading
import dev.dkk115.coy.model.SessionRef
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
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
    /** The name that the core knows the message by, once it has one. */
    val name: String? = null,
    /** The names of the messages that were there before: none of them is this one. */
    val before: Set<String> = emptySet(),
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

        /** Nobody can tell whether the computer has it. */
        Unsure,
    }

    val ref: SessionRef? get() = session?.let { SessionRef(computer, it) }

    /** It is for the person to say what happens with it. */
    val stuck: Boolean get() = state == State.Refused || state == State.Unsure
}

/**
 * What the person has sent, until the conversation shows it. It is on disk, so that a word that was typed outlives the app.
 *
 * A message is given to a connection only while that stands. What waits here can be taken back, and is known not to have run when the app was
 * ended meanwhile. One that had been given away is not sent a second time by itself: the turn could run twice.
 */
class Outbox(
    private val file: File,
    private val cores: Cores,
    private val scope: CoroutineScope,
    private val now: () -> Long = System::currentTimeMillis,
    private val disk: CoroutineDispatcher = Dispatchers.IO.limitedParallelism(1),
) {
    private val box = MutableStateFlow(read())
    val all: StateFlow<List<Outgoing>> = box.asStateFlow()

    private val jobs = ConcurrentHashMap<String, Job>()

    /** Messages to one session go out in the order they were written in. */
    private val turns = ConcurrentHashMap<SessionRef, Mutex>()

    init {
        scope.launch { box.collect { withContext(disk) { write(it) } } }
        box.value.filter { it.state == Outgoing.State.Waiting }.forEach(::carry)
    }

    /** Sends a message, now or when there is a connection. */
    fun send(ref: SessionRef, text: String): String = put(ref.computer, ref.session, null, text, namesIn(cores.conversation(ref).value))

    /** Starts a task, now or when there is a connection. */
    fun start(computer: String, folder: String?, text: String): String = put(computer, null, folder, text, emptySet())

    private fun put(computer: String, session: String?, folder: String?, text: String, before: Set<String>): String {
        val one = Outgoing(UUID.randomUUID().toString(), computer, session, folder, session == null, text, now(), Outgoing.State.Waiting, before = before)
        box.update { it + one }
        carry(one)
        return one.id
    }

    /** Sends once more what did not arrive. */
    fun again(id: String) {
        val one = box.value.find { it.id == id && it.stuck } ?: return
        change(id) { copy(state = Outgoing.State.Waiting, name = null, at = now()) }
        carry(one)
    }

    /** Takes a message out that has not gone, and answers its text; null when it is too late for that. */
    fun takeBack(id: String): String? {
        var text: String? = null
        box.update { all ->
            val one = all.find { it.id == id && (it.stuck || it.state == Outgoing.State.Waiting) }
            text = one?.text
            if (one == null) all else all - one
        }
        if (text != null) jobs.remove(id)?.cancel()
        return text
    }

    /** Nothing goes to a computer that is not known any more. */
    fun forget(computer: String) {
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
        box.update { all -> all.filterNot { it.ref == conversation.ref && !it.task && it.id !in open && it.state != Outgoing.State.Waiting } }
    }

    private fun change(id: String, how: Outgoing.() -> Outgoing) = box.update { all -> all.map { if (it.id == id) it.how() else it } }

    private fun carry(one: Outgoing) {
        jobs[one.id] =
            scope.launch {
                val turn = one.ref?.let { turns.getOrPut(it, ::Mutex) } ?: Mutex()
                turn.withLock {
                    do {
                        cores.computers.first { all -> all.any { it.id == one.computer && it.there } }
                        change(one.id) { copy(state = Outgoing.State.Going) }
                        // It has to be known before it goes: an app that is ended now must not send it again.
                        withContext(disk) { write(box.value) }
                    } while (!deliver(one))
                }
                jobs.remove(one.id)
            }
    }

    /** False when the connection ended before the computer did anything: then it waits for the next one. */
    private suspend fun deliver(one: Outgoing): Boolean {
        try {
            val ref = one.ref
            if (ref == null) {
                val started = cores.startTask(one.computer, one.folder, one.text)
                change(one.id) { copy(state = Outgoing.State.Arrived, session = started.session) }
            } else {
                val name = cores.send(ref, one.text)
                change(one.id) { copy(state = Outgoing.State.Arrived, name = name) }
            }
        } catch (refused: RefusedException) {
            val state =
                when (refused.why) {
                    Refusal.Lost -> Outgoing.State.Waiting
                    Refusal.Unsure -> Outgoing.State.Unsure
                    Refusal.Closed, Refusal.Refused -> Outgoing.State.Refused
                }
            change(one.id) { copy(state = state, name = refused.name) }
            return state != Outgoing.State.Waiting
        }
        return true
    }

    private fun read(): List<Outgoing> = try {
        if (file.exists()) JSONArray(file.readText()).let { all -> List(all.length()) { all.getJSONObject(it).outgoing() } } else emptyList()
    } catch (_: IOException) {
        emptyList()
    } catch (_: JSONException) {
        emptyList()
    }

    @Synchronized
    private fun write(all: List<Outgoing>) {
        val kept = all.filter { it.state != Outgoing.State.Arrived }
        try {
            if (kept.isEmpty()) file.delete() else file.replaceWith(JSONArray(kept.map { it.json() }).toString())
        } catch (_: IOException) {
            // The disk is full. What is in memory still goes out.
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
            name = text("name"),
        )
    }
}

/** The clocks of a phone and of a computer do not agree better than this. */
private const val CLOCKS_APART = 120_000L

/** The names of the messages that a conversation shows, those that wait among them. */
private fun namesIn(conversation: Conversation): Set<String> =
    conversation.rows.flatMapTo(HashSet()) { (it.content as? Content.Person)?.sentAs.orEmpty() } + conversation.about?.waiting.orEmpty().map { it.name }

/**
 * The messages to a conversation that it does not show by itself.
 *
 * A message is told by its name, which this app learns only once the core has answered, while its row may come before that. Until then it is
 * told by its text, among the messages that were not there when it was sent.
 */
fun unseen(all: List<Outgoing>, conversation: Conversation): List<Outgoing> {
    val mine = all.filter { it.ref == conversation.ref }
    if (mine.isEmpty()) return mine
    val names = namesIn(conversation)
    class Shown(val text: String, val names: List<String>, val at: Long?)
    val shown =
        conversation.rows.mapNotNullTo(ArrayList()) { row -> (row.content as? Content.Person)?.let { Shown(it.text.trim(), it.sentAs, row.at) } }
    conversation.about?.waiting.orEmpty().mapTo(shown) { Shown(it.text.trim(), listOf(it.name), null) }
    val claimed = mine.mapNotNullTo(HashSet()) { it.name }
    return mine.filter { one ->
        if (one.name != null) return@filter one.name !in names
        if (one.state == Outgoing.State.Waiting || one.state == Outgoing.State.Refused) return@filter true
        val found =
            shown.firstOrNull { row ->
                row.text == one.text.trim() &&
                    row.names.none { it in claimed || it in one.before } &&
                    (row.at == null || row.at >= one.at - CLOCKS_APART)
            }
        found?.names?.let(claimed::addAll)
        found == null
    }
}
