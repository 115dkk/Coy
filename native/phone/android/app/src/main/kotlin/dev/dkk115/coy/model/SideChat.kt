package dev.dkk115.coy.model

/** The chat beside one task. A null [chosen] leaves the choice to Coy; a null [answers] after a read means nobody can answer. */
data class SideChat(
    val exchanges: List<SideExchange> = emptyList(),
    val sending: String? = null,
    val isRead: Boolean = false,
    val supported: Boolean = true,
    val trouble: SideTrouble? = null,
    val answers: SideAnswerer? = null,
    val chosen: SideAnswerer? = null,
    val tokens: String? = null,
    val cached: Boolean = false,
    /** The last question given back to the draft, until the next try. */
    val refused: SideRefused? = null,
) {
    val isAnswering: Boolean get() = sending != null || exchanges.lastOrNull()?.state == SideState.Running
}

data class SideAnswerer(val choice: ModelChoice, val name: String)

data class SideExchange(
    val id: String,
    val question: String,
    val askedAt: Long,
    val answer: String,
    val state: SideState,
    val trouble: SideTrouble?,
    val model: String,
    /** What is shown in the place of [answer], with links on the files that it names. */
    val linked: String? = null,
)

enum class SideState { Running, Done, Stopped, Failed }

data class SideRefused(val question: String, val trouble: SideTrouble)

data class SideTrouble(val why: SideWhy, val detail: String? = null)

enum class SideWhy { NoConversation, NoModel, Busy, TooLong, OtherVersion, Unreachable, CutOff, NoWords, Other }
