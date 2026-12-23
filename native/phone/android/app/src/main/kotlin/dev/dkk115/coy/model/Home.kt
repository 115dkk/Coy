package dev.dkk115.coy.model

import dev.dkk115.coy.store.Outgoing

/** What the first screen shows: every session once, in the group that says what the person has to do with it. */
data class Home(
    val computers: List<Computer>,
    val waiting: List<Ask>,
    val starting: List<Outgoing>,
    val working: List<Session>,
    val recent: List<Session>,
    /** Some computer has not told its sessions yet and may still do so. */
    val loading: Boolean,
    /** There are older sessions to be read. */
    val more: Boolean,
) {
    val several: Boolean get() = computers.size > 1
    val empty: Boolean get() = waiting.isEmpty() && starting.isEmpty() && working.isEmpty() && recent.isEmpty()

    fun computer(id: String): Computer? = computers.find { it.id == id }
}

/** A request with the session it came up in, and what has become of the person's decision on it. */
data class Ask(val request: Request, val session: Session?, val fate: Fate?)

fun homeOf(computers: List<Computer>, fates: Map<RequestRef, Fate>, outgoing: List<Outgoing>): Home {
    val sessions = computers.flatMap { it.sessions }
    val byRef = sessions.associateBy { it.ref }
    val waiting =
        computers.flatMap { it.answerable }.sortedBy { it.askedAt }.map { Ask(it, byRef[it.session], fates[it.ref]) }
    // One that has its answer goes to where its session is, while the computer still thinks about it.
    val (answered, open) = waiting.partition { it.fate is Fate.Taken }
    val asking = open.mapTo(HashSet()) { it.request.session }
    val goesOn = answered.mapNotNullTo(HashSet()) { it.session?.ref } - asking
    val rest = sessions.filter { it.ref !in asking }.sortedByDescending { it.activeAt }
    val (working, recent) = rest.partition { it.working || it.ref in goesOn }
    return Home(
        computers = computers,
        waiting = open,
        starting = outgoing.filter { it.task && it.state != Outgoing.State.Arrived },
        working = working,
        recent = recent,
        loading = computers.any { !it.known && it.link !is Link.Ended },
        more = computers.any { it.more && it.there },
    )
}
