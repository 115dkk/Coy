package dev.dkk115.coy.telling

import dev.dkk115.coy.core.Cores
import dev.dkk115.coy.model.Asks
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.Content
import dev.dkk115.coy.model.Decision
import dev.dkk115.coy.model.Ending
import dev.dkk115.coy.model.Fate
import dev.dkk115.coy.model.Reading
import dev.dkk115.coy.model.Request
import dev.dkk115.coy.model.RequestRef
import dev.dkk115.coy.model.Session
import dev.dkk115.coy.model.SessionRef
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.time.Duration.Companion.seconds

/**
 * Tells what the person would want to know and does not see: that something waits for them, that a task has ended or failed. It goes by what
 * the computers tell and by nothing of its own, so one that was settled elsewhere goes away, and one that the person has seen in the app does
 * not come again as a notification.
 */
class Teller(
    private val cores: Cores,
    private val shelf: Shelf,
    /** Null while the app is not in sight, or locked. */
    private val looking: StateFlow<Looking?>,
    /** Changes when the notes have to be written anew, with more in them or with less. */
    private val veiled: StateFlow<Boolean>,
    private val scope: CoroutineScope,
) {
    /** The notes that hang there by this run of the app, by their tags. */
    private val notes = LinkedHashMap<String, Note>()

    /** The requests that the person has seen, here or as a notification. */
    private val seen = HashSet<RequestRef>()

    private var working = emptyMap<SessionRef, Boolean>()

    /** The notes that an earlier run of the app has left there. */
    private val left by lazy { shelf.there().toMutableSet() }

    fun start() {
        scope.launch { combine(cores.computers, cores.fates, looking) { computers, _, looking -> computers to looking }.collect { (all, at) -> look(all, at) } }
        scope.launch { veiled.collect { notes.values.toList().forEach { shelf.put(it, quietly = true) } } }
    }

    private fun look(computers: List<Computer>, at: Looking?) {
        val several = computers.size > 1
        computers.forEach { computer ->
            computer.answerable.forEach { asked(it, computer, several, at) }
            sweep(computer)
        }
        val open = computers.flatMapTo(HashSet()) { computer -> computer.answerable.map { it.ref } }
        for (note in notes.values.filterIsInstance<Note.Asks>().filter { it.request.ref !in open }) {
            when (note.fate) {
                null -> {
                    take(note.tag)
                }

                // Its answer is on the way still, and the notification will say what comes of it.
                is Fate.Going -> {}

                // It has said so, and the shelf takes it down after a moment.
                is Fate.Taken, Fate.TooLate, Fate.Failed -> {
                    notes -= note.tag
                }
            }
        }
        seen.retainAll(open)
        tasks(computers, several, at)
    }

    private fun asked(request: Request, computer: Computer, several: Boolean, at: Looking?) {
        val tag = Note.tagOf(request.ref)
        val fate = cores.fates.value[request.ref]
        if (at?.sees(request) == true) {
            seen += request.ref
            take(tag)
        } else if (fate != null) {
            // Answered in the app. What was answered on the notification itself has its own words there.
            val note = notes[tag] as? Note.Asks
            if (note != null && note.fate == null) take(tag)
        } else if (seen.add(request.ref)) {
            val session = computer.sessions.find { it.ref == request.session }
            put(Note.Asks(request, session.name(), computer.name.takeIf { several }))
        }
    }

    /** Notes of a run of the app that was ended: what they told of may have been settled since. */
    private fun sweep(computer: Computer) {
        if (left.isEmpty() || !computer.there || !computer.known) return
        val open = computer.requests.mapTo(HashSet()) { Note.tagOf(it.ref) }
        left.filter { it.startsWith("${Note.ASKS}${computer.id}/") && it !in open }.forEach(::take)
    }

    private fun tasks(computers: List<Computer>, several: Boolean, at: Looking?) {
        val before = working
        val sessions = computers.flatMap { it.sessions }
        working = sessions.associate { it.ref to it.working }
        for (computer in computers) {
            for (session in computer.sessions) {
                if (at?.sees(session.ref) == true || session.working) {
                    take(Note.tagOf(session.ref))
                } else if (computer.there && before[session.ref] == true) {
                    scope.launch { ended(session, computer.name.takeIf { several }) }
                }
            }
        }
        val there = sessions.mapTo(HashSet()) { Note.tagOf(it.ref) }
        notes.keys.filter { it.startsWith(Note.TASK) && it !in there }.forEach(::take)
    }

    /** The list of sessions says that a task works no more. How it ended stands in its conversation alone. */
    private suspend fun ended(session: Session, computer: String?) {
        val ref = session.ref
        cores.follow(ref)
        val conversation =
            try {
                val ended =
                    withTimeoutOrNull(PATIENCE) {
                        cores.conversation(ref).first { it.state == Reading.Open && it.about?.working != true && it.rows.lastTurn() != null }
                    }
                // The computer may make its plan to go on a moment after a limit has stopped it.
                val awaitsPlan = ended?.rows?.lastTurn()?.failure?.limit != null && ended.about?.goesOnAt == null
                val planned = if (awaitsPlan) withTimeoutOrNull(PLANS_WITHIN) { cores.conversation(ref).first { it.about?.goesOnAt != null } } else null
                planned ?: ended
            } finally {
                cores.leave(ref)
            }
        // Meanwhile it may have been gone on with, or the person has opened it.
        if (looking.value?.sees(ref) == true || working[ref] != false) return
        val turn = conversation?.rows?.lastTurn()
        val name = conversation?.about?.title?.ifEmpty { null } ?: session.name()
        when (turn?.ending) {
            // Whoever stopped it knows.
            Ending.Stopped -> {}

            Ending.Failed -> {
                put(Note.Failed(ref, name, computer, turn.failure, conversation.about?.goesOnAt))
            }

            Ending.Done, null -> {
                val last = conversation?.rows?.map { it.content }?.lastOrNull { it.isWords() }
                // A run of an automation without news tells nothing, as on the computer.
                if (last != Content.NothingNew) put(Note.Ended(ref, name, computer, (last as? Content.Reply)?.text))
            }
        }
    }

    /** How the last turn ended; null while its end has not come yet, which may be a moment after the word that nothing works any more. */
    private fun List<dev.dkk115.coy.model.Row>.lastTurn(): Content.TurnEnd? = lastOrNull { it.content.isOfTurn() }?.content as? Content.TurnEnd

    private fun Content.isOfTurn() = when (this) {
        is Content.Notice, is Content.Line, is Content.ModelChanged, is Content.Compacted, Content.Cleared, Content.Forked -> false
        is Content.Person, is Content.Reply, Content.NothingNew, is Content.Thought, is Content.Tool, is Content.Sent, is Content.TurnEnd -> true
    }

    private fun Content.isWords() = this == Content.NothingNew || (this is Content.Reply && text.isNotBlank())

    private fun Session?.name() = this?.title?.lineSequence()?.firstOrNull().orEmpty()

    /** The person has answered on the notification. It goes the way of every other decision, and the notification says what became of it. */
    fun decide(ref: RequestRef, decision: Decision, onDone: () -> Unit = {}) {
        val tag = Note.tagOf(ref)
        val note = notes[tag] as? Note.Asks ?: remembered(ref)
        if (note == null) {
            // It is over, and the notification was from before that.
            shelf.take(tag)
            return onDone()
        }
        val mine =
            cores.decide(ref, decision) { fate ->
                val said = note.copy(fate = fate)
                put(said, quietly = true)
                onDone()
            }
        if (mine) put(note.copy(fate = Fate.Going(decision)), quietly = true) else onDone()
    }

    /** The app was started for the button: the note is one of an earlier run, and the computer may still have the request. */
    private fun remembered(ref: RequestRef): Note.Asks? {
        val computers = cores.computers.value
        val computer = computers.find { it.id == ref.computer } ?: return null
        val request = computer.answerable.find { it.ref == ref }
        // Before the computer has told its requests only it can say whether this one still waits.
        if (request == null && computer.there && computer.known) return null
        val session = computer.sessions.find { it.ref == request?.session }
        val asks = request ?: Request(ref, SessionRef(ref.computer, ""), Asks.Leave("", null, null), null, null, 0, null)
        return Note.Asks(asks, session.name(), computer.name.takeIf { computers.size > 1 })
    }

    private fun put(note: Note, quietly: Boolean = false) {
        notes[note.tag] = note
        shelf.put(note, quietly)
    }

    private fun take(tag: String) {
        val mine = notes.remove(tag) != null
        if (left.remove(tag) || mine) shelf.take(tag)
    }

    private companion object {
        val PATIENCE = 10.seconds
        val PLANS_WITHIN = 3.seconds
    }
}
