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
    /** The model of the next turn. */
    val model: ModelChoice?,
    /** Null before the first reply. */
    val use: ContextUse? = null,
    val plan: Plan? = null,
    /** Null where the agent has set itself no steps. */
    val progress: Progress? = null,
    /** How it can go on where a limit or an error has stopped it, for as long as it ends with that. */
    val ways: WaysOn? = null,
    /** When the computer goes on by itself with a turn that a limit has stopped. */
    val goesOnAt: Long? = null,
    /** Whether the next turn has ultracode. Null in a conversation that cannot have it. */
    val ultracode: Boolean? = null,
    /** The runs of ultracode that go on, also after the turn that has begun them. */
    val runs: List<Run> = emptyList(),
    /** What it works towards, turn after turn. */
    val goal: Goal? = null,
    val undo: PendingUndo? = null,
    val cache: Cache? = null,
    /** Its stored record is damaged: until it is repaired it takes no message. */
    val damage: Damage? = null,
    val older: Older = Older.Nothing,
)

/** What there is of a conversation before the first message that is here. */
enum class Older { Nothing, More, Reading, Failed }

/**
 * [repairable]: the computer can cut the record off where the damage begins. Otherwise the conversation goes on in a copy alone.
 * [keptUntil]: when the last message before the damage was written, where that is known.
 */
data class Damage(val repairable: Boolean, val keptUntil: Long?)

/** A script of the model's that has many agents work at the same time. */
data class Run(val id: String, val name: String, val done: Int, val of: Int, val failed: Int, val since: Long)

data class Waiting(val name: String, val text: String)

data class Row(
    /** Stays the same for as long as the row is there. */
    val id: String,
    val at: Long?,
    val content: Content,
)

/** Who wrote a message that is not the person's own. */
sealed interface Sender {
    data object Automation : Sender

    /** An agent of another conversation. [title]: that conversation's, as it was then, where the message tells. */
    data class Session(val ref: SessionRef, val title: String?) : Sender
}

sealed interface Content {
    /** [sentAs]: the names that its senders gave it. [attached]: the names of what came with it. */
    data class Person(
        val text: String,
        val sentAs: List<String> = emptyList(),
        val attached: List<String> = emptyList(),
        val thumbnails: List<String?> = emptyList(),
        /** The conversation can go back to it, and go on from it in a new one. */
        val returns: Boolean = false,
        /** The skills that it called. */
        val skills: List<String> = emptyList(),
        /** Who wrote it, when it was not the person. */
        val from: Sender? = null,
    ) : Content

    /**
     * A part of the reply, in Markdown. It grows while the turn runs. [branches]: a new conversation can go on from it, once its turn has ended.
     * [linked]: what is shown in the place of [text], with links on the files that it names. It is never copied or sent.
     */
    data class Reply(val text: String, val branches: Boolean = false, val linked: String? = null) : Content

    /** The reply of an automation's run that has nothing to tell. */
    data object NothingNew : Content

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

    /** Files that an agent has sent to a phone, or meant to. [here]: to this one. [phone]: what the phone is called, when that is known. */
    data class Sent(val here: Boolean, val phone: String?, val files: List<SentFile>) : Content

    data class TurnEnd(val ending: Ending, val workedMs: Long, val tools: Int?, val changes: TurnChanges?, val failure: Failure?) : Content

    /** What came before was summed up to make room: from [before] tokens to [after], as they are written, where the computer tells. */
    data class Compacted(val running: Boolean, val failed: Boolean, val before: String? = null, val after: String? = null) : Content

    /** The person has emptied the context: the model knows nothing of what is before this. */
    data object Cleared : Content

    data class ModelChanged(val model: String) : Content

    data object Forked : Content

    data class Notice(val tone: Tone, val text: String, val code: String?, val names: Map<String, String>) : Content

    /** What else there is to say, by its facts. */
    data class Line(val facts: List<String>) : Content
}

/** [transfer]: what the list of files has it under; null for one that was not sent, for the reason [kept], which is a word of the core's. */
data class SentFile(val name: String, val size: Long?, val transfer: String?, val kept: String? = null)

enum class ToolState { Running, Done, Warned, Failed, Unknown }

/** Auto mode did not let the call run. [forGood]: also when the person asks for it. */
data class Blocked(val forGood: Boolean, val rule: String?, val reason: String?)

/** A sub-agent that was given the work. [session] is its own, which can be opened like any other. */
data class Agent(val name: String, val tag: String?, val session: SessionRef?)

enum class Ending { Done, Stopped, Failed }

/** [limit]: a limit is used up, which is said in place of the [summary]. */
data class Failure(val summary: String, val recovery: String?, val details: String?, val limit: UsedUp? = null)

/** [provider]: its name, where that is known. [until]: when the limit starts anew, where the provider has said it. */
data class UsedUp(val provider: String?, val until: Long?)

enum class Tone { Info, Warning, Error }
