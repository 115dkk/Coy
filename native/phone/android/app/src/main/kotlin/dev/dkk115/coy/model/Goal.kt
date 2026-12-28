package dev.dkk115.coy.model

/**
 * What a conversation works towards, turn after turn, until it is reached. [limitMs]: how long it may take, where that was limited. The time
 * goes on beyond [usedMs] since [runsSince], which is null while it stands still.
 */
data class Goal(val words: String, val state: GoalState, val turns: Int, val limitMs: Long?, val usedMs: Long, val runsSince: Long?) {
    /** The time that it has taken at [now]. */
    fun worked(now: Long): Long = (usedMs + (runsSince?.let { (now - it).coerceAtLeast(0) } ?: 0)).coerceAtMost(limitMs ?: Long.MAX_VALUE)

    /** It is changed then, and no other is set beside it. */
    val lasts: Boolean get() = state != GoalState.Reached
}

sealed interface GoalState {
    data object Active : GoalState

    data object Paused : GoalState

    /** The agent has asked something. */
    data object Asks : GoalState

    /** The agent gave it up for now, or a turn failed: [why], in its words or the provider's. */
    data class Blocked(val why: String) : GoalState

    data object OutOfUsage : GoalState

    data object OutOfTime : GoalState

    data object Reached : GoalState
}

/** What a person does with a goal. [GoOn]: the agent takes its next turn, of which the computer starts none by itself. */
enum class GoalAct { Pause, Resume, GoOn, End, PutAway }
