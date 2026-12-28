package dev.dkk115.coy.telling

import dev.dkk115.coy.model.Failure
import dev.dkk115.coy.model.Fate
import dev.dkk115.coy.model.Request
import dev.dkk115.coy.model.RequestRef
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.ui.Place

/** What the person is looking at. [list]: the sessions of all computers with everything that waits are in sight, on a tablet beside the place. */
data class Looking(val place: Place, val list: Boolean) {
    /** Beside a conversation there is only a line for it: whoever leaves with it unanswered has to hear of it still. */
    fun sees(request: Request): Boolean = list || place == Place.Asked(request.ref) || place == Place.Talk(request.session)

    /** What becomes of the work of a session. The side chat says that too. */
    fun sees(session: SessionRef): Boolean = list || place == Place.Talk(session) || place == Place.Side(session)
}

/** Something that the phone tells while nobody looks. There is one for each [tag] at most. */
sealed interface Note {
    val tag: String

    /** Where a tap on it leads. */
    val place: Place

    /** The title of the session. */
    val session: String

    /** The name of the computer, when there are several. */
    val computer: String?

    /** [fate]: what has become of the answer that was given in the notification. */
    data class Asks(val request: Request, override val session: String, override val computer: String?, val fate: Fate? = null) : Note {
        override val tag get() = tagOf(request.ref)
        override val place get() = Place.Asked(request.ref)
    }

    /** [said]: the last words of the answer. */
    data class Ended(val ref: SessionRef, override val session: String, override val computer: String?, val said: String?) : Note {
        override val tag get() = tagOf(ref)
        override val place get() = Place.Talk(ref)
    }

    /** [goesOnAt]: when the computer goes on by itself, where a limit has stopped it. */
    data class Failed(val ref: SessionRef, override val session: String, override val computer: String?, val why: Failure?, val goesOnAt: Long? = null) :
        Note {
        override val tag get() = tagOf(ref)
        override val place get() = Place.Talk(ref)
    }

    companion object {
        const val ASKS = "ask/"
        const val TASK = "task/"

        fun tagOf(ref: RequestRef) = "$ASKS${ref.computer}/${ref.id}"

        fun tagOf(ref: SessionRef) = "$TASK${ref.computer}/${ref.session}"
    }
}

/** Where the notes hang: the notifications of the phone. */
interface Shelf {
    /** Hangs it up in the place of the one with its tag. [quietly]: the person has heard of it already. */
    fun put(note: Note, quietly: Boolean)

    fun take(tag: String)

    /** The tags of those that hang there, also from an earlier run of the app. */
    fun there(): Set<String>
}
