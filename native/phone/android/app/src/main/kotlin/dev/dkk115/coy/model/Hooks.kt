package dev.dkk115.coy.model

/** A settings page (null for personal and plugin hooks only), or the question over a message field. */
sealed interface HookTarget {
    data class Page(val project: String? = null) : HookTarget

    data class Card(val here: Here) : HookTarget
}

sealed interface HookView {
    data object Reading : HookView

    data class Page(val page: HookPage) : HookView

    /** Null when there is nothing to ask. */
    data class Card(val card: HookCard?) : HookView

    data class Failed(val why: HookFailure) : HookView
}

sealed interface HookFailure {
    data object OldComputer : HookFailure

    data object Busy : HookFailure

    data class Refused(val reason: String) : HookFailure

    data object Away : HookFailure

    /** The link was lost. The next read says whether the change arrived. */
    data object Unknown : HookFailure

    data object Failed : HookFailure
}

data class HookPage(val all: HookSwitch, val groups: List<HookGroup>, val folder: HookFolder?, val problems: List<HookProblem>)

data class HookProblem(val file: String, val text: String)

data class HookSwitch(val on: Boolean, val isChanging: Boolean, val refused: String?)

data class HookFolder(val path: String, val answer: FolderAnswer, val isChanging: Boolean, val refused: String?)

/** None forgets a previous answer. */
enum class FolderAnswer { None, Yes, No }

data class HookCard(val path: String, val rows: List<HookRow>, val isChanging: Boolean, val refused: String?)

data class HookGroup(val owner: HookOwner, val rows: List<HookRow>)

sealed interface HookOwner {
    data object Own : HookOwner

    data object Env : HookOwner

    data class Plugin(val id: String, val title: String) : HookOwner

    data class Project(val path: String) : HookOwner
}

data class HookRow(
    /** The key of the switch, not a title. */
    val name: String,
    val moment: HookMoment,
    val event: String,
    val matcher: String?,
    val runs: HookRuns,
    val switch: HookSwitch,
    val quiet: HookQuiet?,
    /** Null for every agent; empty for nobody. */
    val agents: List<String>?,
    val byModel: Boolean,
    val isNew: Boolean,
)

sealed interface HookRuns {
    data class Program(val line: String, val name: String) : HookRuns

    data class Address(val line: String) : HookRuns

    data class Tool(val line: String) : HookRuns

    data class Question(val line: String) : HookRuns

    data class Rule(val action: HookRule) : HookRuns
}

enum class HookRule { Allow, Ask, Refuse, Change }

enum class HookMoment {
    BeforeTool,
    AfterTool,
    ToolFailed,
    AfterTools,
    MessageSent,
    TurnEnds,
    TurnFails,
    AgentStarts,
    AgentEnds,
    ConversationOpens,
    ConversationCloses,
    BeforeCompaction,
    AfterCompaction,
    FolderChanges,
    Unknown,
}

enum class HookQuiet { AllOff, Unanswered, Refused, PluginOff, OtherSystem, OffInFile, UnknownMoment, Nobody }
