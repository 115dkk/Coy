package dev.dkk115.coy.model

/** A conversation that is followed. */
data class Conversation(val ref: SessionRef, val rows: List<Row> = emptyList(), val about: About? = null, val state: Reading = Reading.Opening)

enum class Reading {
    /** The computer has not told it yet. What was read before is shown meanwhile. */
    Opening,
    Open,

    /** The computer does not open it. */
    Refused,

    /** It was archived or deleted at the computer. */
    Gone,
}

/** What stands around the rows. */
data class About(
    val title: String,
    val working: Boolean,
    val doing: Doing?,
    /** The messages that wait for the running turn, the next one first. */
    val waiting: List<Waiting>,
    val model: String?,
)

data class Waiting(val name: String, val text: String)

data class Row(
    /** Stays the same for as long as the row is there. */
    val id: String,
    val at: Long?,
    val content: Content,
)

sealed interface Content {
    /** [sentAs]: the names that its senders gave it. [attached]: the names of what came with it. */
    data class Person(val text: String, val sentAs: List<String> = emptyList(), val attached: List<String> = emptyList()) : Content

    /** A part of the reply, in Markdown. It grows while the turn runs. */
    data class Reply(val text: String) : Content

    data class Thought(val line: String?, val text: String, val running: Boolean) : Content

    /** One call of a tool, or several of one kind. The words are the core's own, in English. */
    data class Tool(
        val name: String,
        val label: String,
        val summary: String,
        /** The summary is words, and no path or command. */
        val prose: Boolean,
        val state: ToolState,
        val outcome: String?,
        val body: String?,
        val runningSince: Long?,
        val blocked: Blocked? = null,
        val agent: Agent? = null,
    ) : Content

    data class TurnEnd(val ending: Ending, val workedMs: Long, val tools: Int?, val changedFiles: Int, val failure: Failure?) : Content

    /** What came before was summed up to make room. */
    data class Compacted(val running: Boolean, val failed: Boolean) : Content

    data class ModelChanged(val model: String) : Content

    data object Forked : Content

    data class Notice(val tone: Tone, val text: String, val code: String?, val names: Map<String, String>) : Content

    data class Line(val text: String) : Content
}

enum class ToolState { Running, Done, Warned, Failed, Unknown }

/** Auto mode did not let the call run. [forGood]: also when the person asks for it. */
data class Blocked(val forGood: Boolean, val rule: String?, val reason: String?)

/** A sub-agent that was given the work. [session] is its own, which can be opened like any other. */
data class Agent(val name: String, val tag: String?, val session: SessionRef?)

enum class Ending { Done, Stopped, Failed }

data class Failure(val summary: String, val recovery: String?, val details: String?)

enum class Tone { Info, Warning, Error }
