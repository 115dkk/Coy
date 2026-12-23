package dev.dkk115.coy.telling

import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.store.Outgoing

/** Why the connections are to be held while the app is not in sight, for the notification that says so. */
data class Stay(
    /** The computers that are held to, and whether each is there. */
    val computers: List<Pair<String, Boolean>>,
    val working: Int,
    val waiting: Int,
    /** The person is at the computer and compares the digits. */
    val pairing: Boolean = false,
)

/** Someone may have switched the computer off while it worked. After this long without a word nobody waits for it any more. */
const val GIVE_UP_MS = 10 * 60_000L

/**
 * What there is to stay connected for. Null when there is nothing: then the phone may put the app to sleep, and the connections with it.
 * [inSight]: the app is, and needs no leave to stay. [always]: the person wants it, whether anything is going on or not.
 */
fun stayFor(
    computers: List<Computer>,
    outgoing: List<Outgoing>,
    /** The person has answered a request, and the answer has not arrived. */
    deciding: Boolean,
    pairing: Boolean,
    always: Boolean,
    inSight: Boolean,
    now: Long,
): Stay? {
    val held = computers.filter { it.link !is Link.Ended }
    val lively = held.filter { it.there || (it.lastThere ?: 0) > now - GIVE_UP_MS }
    val working = lively.sumOf { computer -> computer.sessions.count { it.working } }
    val waiting = lively.sumOf { it.answerable.size }
    // What waits for a connection goes out with the next one, and there is no telling when that is.
    val going = outgoing.any { one -> (one.state == Outgoing.State.Going || one.state == Outgoing.State.Unsure) && lively.any { it.id == one.computer } }
    val needed = if (inSight) always && held.isNotEmpty() else pairing || deciding || going || working + waiting > 0 || (always && held.isNotEmpty())
    if (!needed) return null
    return Stay((if (always || deciding) held else lively).map { it.name to it.there }, working, waiting, pairing)
}
