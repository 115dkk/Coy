package dev.dkk115.coy.store

import android.net.Uri
import kotlinx.coroutines.flow.StateFlow

/** What lies beside the words that are being written, for each conversation and for a new task. It outlives the app, as the words do. */
interface Attaching {
    val all: StateFlow<Map<Slot, List<Piece>>>

    /**
     * Puts pictures to a message: from the phone's picker, the camera, the keyboard or the clipboard. They are in [all] at once, in their order,
     * and each is copied in its turn. [brief]: the right to read them ends when this returns, as with what a keyboard hands over.
     */
    fun pictures(slot: Slot, at: List<Uri>, brief: Boolean = false)

    /**
     * Puts files to it that go into the folder of the work. In a conversation they are on their way at once; those of a new task wait until it
     * is sent. [metered]: the person was told that they go over mobile data.
     */
    fun files(slot: Slot, at: List<Uri>, metered: Boolean)

    /** Takes one out again, or all. What was on its way for this message alone is not sent any further. */
    fun drop(slot: Slot, id: String? = null)

    /** What was there goes out with the message that is sent now, and the field has nothing any more. */
    fun take(slot: Slot): List<Piece>

    /** A message that was taken back brings what it had. */
    fun giveBack(slot: Slot, pieces: List<Piece>)
}
