package dev.dkk115.coy.model

// How far the work is, as the library tells it. Which step is in hand, what counts and whether anybody is at it is decided there
// (`step_list.rs`), for the desktop as well.

/** So many steps are done, of those that were not dropped. [inHand]: the words of the step in hand, where they are told. */
data class HowFar(val done: Int, val of: Int, val inHand: String? = null) {
    /** From 0 to 1. */
    val part: Float get() = if (of == 0) 0f else done.coerceAtMost(of).toFloat() / of
}

/** The steps that the agent of a conversation has set itself, in the order in which they are shown. */
data class Progress(
    val far: HowFar,
    val pace: Pace,
    /** The step in hand first, and its phase with it. */
    val left: List<StepGroup>,
    val dropped: List<Step> = emptyList(),
    val done: List<Step> = emptyList(),
    /** The agents that work beside the conversation's own now. */
    val agents: List<AgentProgress> = emptyList(),
) {
    enum class Pace {
        GoesOn,

        /** Nobody is at them just now: the person is asked something, or a turn has ended a moment ago. */
        Rests,

        /** Some are left, and nobody has been at them for a while. */
        Stopped,

        /** None is left. */
        Finished,
    }
}

/** What is left of a phase. */
data class StepGroup(val heading: Heading, val steps: List<Step>) {
    sealed interface Heading {
        /** There is one group alone. */
        data object None : Heading

        data class Phase(val name: String) : Heading

        /** The steps that belong to no phase, beside others that do. */
        data object Others : Heading
    }
}

data class Step(
    /** Stays the same for as long as the step is on the list, whatever becomes of it. */
    val id: String,
    val words: String,
    /** What came of it, or why it was dropped. */
    val note: String?,
    val state: State,
) {
    enum class State { Open, InHand, Done, Dropped }
}

/** [far]: null for one that keeps no list. [waits]: for the person. */
data class AgentProgress(val name: String, val far: HowFar?, val waits: Boolean)

/**
 * The steps of a list that somebody is looking at, in the places in which they were [before]: one that is done or dropped meanwhile stays
 * where the eye is and has another sign, and a new one comes at the end of its phase. At first, with nothing before, it is what is left, or
 * what is done where nothing is.
 */
fun Progress.held(before: List<StepGroup>?): List<StepGroup> {
    if (before == null) return left.ifEmpty { listOf(StepGroup(StepGroup.Heading.None, done)).filter { it.steps.isNotEmpty() } }
    val now = (left.flatMap { it.steps } + dropped + done).associateBy { it.id }
    val held = before.map { group -> group.copy(steps = group.steps.mapNotNull { now[it.id] }) }.filter { it.steps.isNotEmpty() }
    val there = held.flatMapTo(HashSet()) { group -> group.steps.map { it.id } }
    return left.fold(held) { all, group ->
        val fresh = group.steps.filter { it.id !in there }
        val at = all.indexOfFirst { it.heading == group.heading }
        when {
            fresh.isEmpty() -> all
            at < 0 -> all + group.copy(steps = fresh)
            else -> all.mapIndexed { place, one -> if (place == at) one.copy(steps = one.steps + fresh) else one }
        }
    }
}
