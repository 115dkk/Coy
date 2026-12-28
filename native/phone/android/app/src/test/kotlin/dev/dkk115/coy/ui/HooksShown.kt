package dev.dkk115.coy.ui

import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalResources
import dev.dkk115.coy.R
import dev.dkk115.coy.core.Folder
import dev.dkk115.coy.model.FolderAnswer
import dev.dkk115.coy.model.HookCard
import dev.dkk115.coy.model.HookFailure
import dev.dkk115.coy.model.HookFolder
import dev.dkk115.coy.model.HookGroup
import dev.dkk115.coy.model.HookMoment
import dev.dkk115.coy.model.HookOwner
import dev.dkk115.coy.model.HookPage
import dev.dkk115.coy.model.HookProblem
import dev.dkk115.coy.model.HookQuiet
import dev.dkk115.coy.model.HookRow
import dev.dkk115.coy.model.HookRule
import dev.dkk115.coy.model.HookRuns
import dev.dkk115.coy.model.HookSwitch
import dev.dkk115.coy.ui.conversation.ConversationScreen
import dev.dkk115.coy.ui.conversation.TalkActions
import dev.dkk115.coy.ui.home.HomeActions
import dev.dkk115.coy.ui.home.HomeScreen
import dev.dkk115.coy.ui.hooks.HookAsk
import dev.dkk115.coy.ui.hooks.HookAskDetail
import dev.dkk115.coy.ui.hooks.HookDetail
import dev.dkk115.coy.ui.hooks.HooksActions
import dev.dkk115.coy.ui.hooks.HooksScreen
import dev.dkk115.coy.ui.hooks.HooksShown
import dev.dkk115.coy.ui.hooks.title
import dev.dkk115.coy.ui.settings.ConfigActions
import dev.dkk115.coy.ui.settings.ConfigScreen
import dev.dkk115.coy.ui.settings.ConfigState
import dev.dkk115.coy.ui.settings.withHooks
import dev.dkk115.coy.ui.task.FolderList
import dev.dkk115.coy.ui.task.Folders
import dev.dkk115.coy.words.standing
import dev.dkk115.coy.words.text

/** Hooks as a computer tells them, of every kind and with every reason not to run. */
internal object Hooked {
    const val FOLDER = "/home/mina/work/coy"
    private const val LOG = "/home/mina/.coy/hooks/ran.txt"

    fun row(
        name: String,
        moment: HookMoment = HookMoment.BeforeTool,
        runs: HookRuns = HookRuns.Program("node /home/mina/.coy/hooks/$name.mjs --strict", "$name.mjs"),
        matcher: String? = null,
        on: Boolean = true,
        quiet: HookQuiet? = null,
        agents: List<String>? = null,
        byModel: Boolean = false,
        isNew: Boolean = false,
        event: String = "PreToolUse",
        changing: Boolean = false,
        refused: String? = null,
    ) = HookRow("own/$event/$name", moment, event, matcher, runs, HookSwitch(on, changing, refused), quiet, agents, byModel, isNew)

    private fun program(line: String, name: String) = HookRuns.Program(line, name)

    private val own =
        listOf(
            row("guard", matcher = "shell", runs = program("node /home/mina/.coy/hooks/guard.mjs --strict --log $LOG", "guard.mjs")),
            row("format", HookMoment.AfterTool, program("/home/mina/bin/format", "format"), "write, edit", on = false, event = "PostToolUse"),
            row("close", HookMoment.ConversationCloses, HookRuns.Address("https://hooks.example.com/coy/session"), event = "SessionEnd"),
            row(
                "notify",
                HookMoment.Unknown,
                program("notify-send Coy", "notify-send"),
                quiet = HookQuiet.UnknownMoment,
                event = "Notification",
            ),
        )

    private val formatter =
        listOf(
            row("f1", HookMoment.AfterTool, program("python3 \"\${CLAUDE_PLUGIN_ROOT}/format.py\"", "format.py"), "Write, Edit", agents = listOf("worker")),
            row("f2", HookMoment.AgentEnds, program("./end.sh", "end.sh"), agents = listOf("worker"), event = "SubagentStop"),
        )

    private val guard =
        listOf(
            row("g1", runs = program("\"\${CLAUDE_PLUGIN_ROOT}/bin/guard\" --strict", "guard"), matcher = "Bash"),
            row("g2", runs = program("\${CLAUDE_PLUGIN_ROOT}/bin/guard.exe", "guard.exe"), matcher = "Bash, Write", quiet = HookQuiet.OtherSystem),
            row(
                "g3",
                runs = HookRuns.Question("Refuse an address that is not on the web, such as one of this computer. Here is the call: \$ARGUMENTS"),
                matcher = "WebFetch",
            ),
            row("g4", HookMoment.AfterTool, HookRuns.Tool("guard check"), "Write, Edit, MultiEdit", event = "PostToolUse"),
        )

    val ofProject =
        listOf(
            row("p1", runs = program("./scripts/audit.sh --all", "audit.sh"), matcher = "shell"),
            row("p2", runs = HookRuns.Rule(HookRule.Ask), matcher = "shell"),
            row("p3", HookMoment.AfterTool, program("./scripts/format.sh", "format.sh"), "write, edit", event = "PostToolUse"),
            row("p4", HookMoment.TurnEnds, program("npm test --silent && ./scripts/save.sh", "npm"), event = "Stop"),
            row("p5", HookMoment.ConversationOpens, program("./scripts/begin.sh", "begin.sh"), event = "SessionStart"),
        )

    /** [answer]: null without a project. */
    fun page(answer: FolderAnswer? = FolderAnswer.Yes, all: Boolean = true, new: Boolean = false, many: Int = 0): HookPage {
        val why =
            when (answer) {
                FolderAnswer.None -> HookQuiet.Unanswered
                FolderAnswer.No -> HookQuiet.Refused
                else -> null
            }
        val more = List(many) { row("m$it", runs = program("./hooks/check-$it", "check-$it"), matcher = "shell") }
        val groups =
            listOfNotNull(
                HookGroup(HookOwner.Own, own + more),
                HookGroup(HookOwner.Plugin("formatter", "Formatter"), formatter),
                HookGroup(HookOwner.Plugin("guard", "Git Guard"), guard),
                answer?.let { HookGroup(HookOwner.Project(FOLDER), ofProject.mapIndexed { at, one -> one.copy(quiet = why, isNew = new && at in 1..2) }) },
            )
        val shown =
            if (all) groups else groups.map { group -> group.copy(rows = group.rows.map { it.copy(quiet = HookQuiet.AllOff.takeIf { _ -> it.switch.on }) }) }
        return HookPage(HookSwitch(all, false, null), shown, answer?.let { HookFolder(FOLDER, it, false, null) }, emptyList())
    }

    val problem = HookProblem("/home/mina/.coy/data/hooks/hooks.json", "not valid JSON: Unexpected end of JSON input at line 2 column 1")

    val folders = Folders.Known(listOf(Folder(FOLDER, "coy"), Folder("/home/mina/work/payments", "payments")))

    fun card(count: Int = 5, refused: String? = null) = HookCard(FOLDER, ofProject.take(count).map { it.copy(quiet = HookQuiet.Unanswered) }, false, refused)
}

private fun hooks(project: String? = Hooked.FOLDER, first: Int = 0, change: HooksShown.() -> HooksShown = { this }, page: () -> HookPage?): Screen =
    { shown, _ ->
        val at = rememberLazyListState(first)
        val state = HooksShown(shown.name, page(), project = project, folders = Hooked.folders, agents = mapOf("worker" to "Worker")).change()
        HooksScreen(state, HooksActions(), list = at)
    }

private fun detail(row: () -> HookRow): Screen = { shown, wide ->
    hooks { Hooked.page() }(shown, wide)
    Sheet { HookDetail(row(), HookOwner.Own.title(), mapOf("worker" to "Worker")) }
}

@Composable
private fun Asked(shown: Shown, wide: Boolean, asks: Boolean = false, typed: String = "", ask: HookAsk = HookAsk(Hooked.card())) {
    val talk = remember { (if (asks) shown.talkAsked() else shown.talkDone()).copy(hooks = ask) }
    ConversationScreen(talk, remember { TextFieldState(typed) }, TalkActions(back = {}.takeIf { !wide }))
}

@Composable
private fun AskedAtHome(shown: Shown, typed: String = "", keys: Boolean = false, busy: Boolean = false) {
    val home = remember { if (busy) shown.busy() else shown.calm() }
    HomeScreen(home, taskOf(home, typed, Hooked.FOLDER, keys = keys)?.copy(hooks = HookAsk(Hooked.card())), HomeActions())
}

/** The page of the hooks, and the question about those of a folder. */
internal val HOOKS: Map<String, Screen> =
    linkedMapOf(
        "hooks" to hooks { Hooked.page() },
        "hooks-end" to hooks(first = 30) { Hooked.page(FolderAnswer.Yes).copy(problems = listOf(Hooked.problem)) },
        "hooks-off" to hooks { Hooked.page(all = false) },
        "hooks-unanswered" to hooks(first = 30) { Hooked.page(FolderAnswer.None) },
        "hooks-refused" to hooks(first = 30) { Hooked.page(FolderAnswer.No) },
        "hooks-new" to hooks(first = 30) { Hooked.page(new = true) },
        "hooks-many" to hooks { Hooked.page(many = 40) },
        "hooks-no-project" to hooks(project = null, first = 30) { Hooked.page(null) },
        "hooks-empty" to hooks(project = null) { HookPage(HookSwitch(true, false, null), emptyList(), null, emptyList()) },
        "hooks-plugin-off" to
            hooks {
                Hooked.page().run { copy(groups = groups.drop(1).map { group -> group.copy(rows = group.rows.map { it.copy(quiet = HookQuiet.PluginOff) }) }) }
            },
        "hooks-not-saved" to
            hooks {
                Hooked.page().run {
                    val rows = groups[0].rows.toMutableList()
                    rows[0] = rows[0].run { copy(switch = switch.copy(refused = "The disk is full.")) }
                    copy(groups = listOf(HookGroup(HookOwner.Own, rows)) + groups.drop(1))
                }
            },
        "hooks-away" to hooks(change = { copy(link = dev.dkk115.coy.ui.parts.LinkWords("Connecting", trying = true)) }) { Hooked.page() },
        "hooks-old" to hooks(change = { copy(failed = HookFailure.OldComputer) }) { null },
        "hooks-unread" to hooks(change = { copy(failed = HookFailure.Failed) }) { null },
        "hooks-row" to detail { Hooked.page().groups[0].rows[0] },
        "hooks-row-model" to detail { Hooked.page().groups[2].rows[2].copy(agents = listOf("worker", "reviewer"), byModel = true) },
        "hooks-row-other" to detail { Hooked.page().groups[2].rows[1] },
        "hooks-folders" to { shown, wide ->
            hooks { Hooked.page() }(shown, wide)
            Sheet { FolderList(Hooked.folders, Hooked.FOLDER, {}, text(R.string.hooks_project_pick)) {} }
        },
        "hooks-entry" to { shown, _ ->
            val pages = remember { ConfigShown(shown.korean) }
            val resources = LocalResources.current
            val state = ConfigState.There(pages.home).withHooks(resources.text(R.string.hooks), resources.standing(Hooked.page(null)))
            ConfigScreen(state, null, shown.name, null, ConfigActions())
        },
        "hooks-ask" to { shown, wide -> Asked(shown, wide) },
        "hooks-ask-one" to { shown, wide -> Asked(shown, wide, ask = HookAsk(Hooked.card(1))) },
        "hooks-ask-not-saved" to { shown, wide -> Asked(shown, wide, ask = HookAsk(Hooked.card(refused = "The disk is full."))) },
        "hooks-ask-request" to { shown, wide -> Asked(shown, wide, asks = true) },
        "hooks-ask-typing" to { shown, wide -> OverKeyboard { Asked(shown, wide, typed = "OK") } },
        "hooks-ask-sheet" to { shown, wide ->
            Asked(shown, wide)
            Sheet { HookAskDetail(HookAsk(Hooked.card())) }
        },
        "hooks-ask-task" to { shown, _ -> AskedAtHome(shown) },
        "hooks-ask-task-written" to { shown, _ -> AskedAtHome(shown, shown.say("릴리스 노트를 써 주세요", "Schreib die Release Notes")) },
        "hooks-ask-task-busy" to { shown, _ -> AskedAtHome(shown, busy = true) },
        "hooks-ask-task-typing" to { shown, _ -> OverKeyboard { AskedAtHome(shown, keys = true) } },
    )
