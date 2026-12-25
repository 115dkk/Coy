package dev.dkk115.coy.telling

import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.HowFar
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.Stage
import dev.dkk115.coy.store.Outgoing
import dev.dkk115.coy.store.Passing

/** Why the connections are to be held while the app is not in sight, for the notification that says so. */
data class Stay(
    /** The computers that are held to, and whether each is there. */
    val computers: List<Pair<String, Boolean>>,
    val working: Int,
    val waiting: Int,
    /** The person is at the computer and compares the digits. */
    val pairing: Boolean = false,
    /** Files are on their way. */
    val files: Boolean = false,
    /** The one task that works, when nothing else is to be told and it says how far it is. */
    val task: Task? = null,
) {
    data class Task(val title: String, val far: HowFar)
}

/** What there is to do for files. */
data class FileWork(
    /** The computers with files that may move now, or that wait to be told of. */
    val computers: Set<String> = emptySet(),
    /** Some are being got ready to be sent. */
    val ready: Boolean = false,
    /** Some can be read only for as long as the app is held. The person was told that they go as soon as the computer is there. */
    val lent: Boolean = false,
    /** The computers that have not heard yet what the person said about files. */
    val telling: Set<String> = emptySet(),
)

fun fileWorkOf(passing: Passing, lent: Boolean, telling: Set<String> = emptySet()): FileWork {
    val unheard = passing.files.filterValues { parcels -> parcels.all.any { it.stage == Stage.Unheard } }.keys
    return FileWork(passing.moving.mapTo(HashSet()) { it.ref.computer } + unheard, passing.ready.isNotEmpty(), lent, telling)
}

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
    files: FileWork = FileWork(),
): Stay? {
    val held = computers.filter { it.link !is Link.Ended }
    val lively = held.filter { it.there || (it.lastThere ?: 0) > now - GIVE_UP_MS }
    val working = lively.sumOf { computer -> computer.sessions.count { it.working } }
    val waiting = lively.sumOf { it.answerable.size }
    // What waits for a connection goes out with the next one, and there is no telling when that is.
    val going = outgoing.any { one -> (one.state == Outgoing.State.Going || one.state == Outgoing.State.Unsure) && lively.any { it.id == one.computer } }
    // The app may have been asleep for hours before the person answered a notification, and the computer is not back yet.
    val telling = held.any { it.id in files.telling }
    val passing = files.ready || telling || (files.lent && held.isNotEmpty()) || lively.any { it.id in files.computers }
    val lasting = always && held.isNotEmpty()
    // What another app has lent is held from the first moment: the share is over when its sheet is closed.
    val needed = if (inSight) lasting || files.lent || files.ready else pairing || deciding || going || passing || working + waiting > 0 || lasting
    if (!needed) return null
    val alone = lively.filter { it.there }.flatMap { it.sessions }.filter { it.working }.takeIf { working == 1 && waiting == 0 && !pairing }?.singleOrNull()
    val task = alone?.far?.let { Stay.Task(alone.title.lineSequence().first(), it) }
    val computers = (if (always || deciding || files.lent || telling) held else lively).map { it.name to it.there }
    return Stay(computers, working, waiting, pairing, passing, task)
}
