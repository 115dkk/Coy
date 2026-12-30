package dev.dkk115.coy.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import dev.dkk115.coy.model.Confirms
import dev.dkk115.coy.model.Entry
import dev.dkk115.coy.model.ModelChoice
import dev.dkk115.coy.model.ModelGroup
import dev.dkk115.coy.model.ModelName
import dev.dkk115.coy.model.Say
import dev.dkk115.coy.model.Setting
import dev.dkk115.coy.model.SettingChange
import dev.dkk115.coy.model.SettingKind
import dev.dkk115.coy.model.SettingOption
import dev.dkk115.coy.model.SettingsGroup
import dev.dkk115.coy.model.SettingsPage
import dev.dkk115.coy.ui.home.HomeActions
import dev.dkk115.coy.ui.home.HomeScreen
import dev.dkk115.coy.ui.parts.LinkWords
import dev.dkk115.coy.ui.settings.ConfigActions
import dev.dkk115.coy.ui.settings.ConfigScreen
import dev.dkk115.coy.ui.settings.ConfigState
import dev.dkk115.coy.ui.settings.NotTaken
import dev.dkk115.coy.ui.settings.Opened
import org.json.JSONObject
import java.io.File

/**
 * Pages of settings as the computer describes them, in the words of the desktop's own catalogs. `coy-presentation` makes the real ones
 * (`settings/`); these have what is hard to draw.
 */
internal class ConfigShown(private val korean: Boolean) {
    private val words = if (korean) KOREAN else GERMAN

    /** The words that the desktop has for [key]. */
    private fun say(key: String, vararg given: Pair<String, String>): Say {
        val text = words[key] ?: error("the desktop does not say: $key")
        return Say(given.fold(text) { said, (name, value) -> said.replace("{{$name}}", value) }, own = true)
    }

    private fun own(text: String) = Say(text, own = true)

    private fun said(ko: String, de: String) = if (korean) ko else de

    private fun item(id: String, title: String, kind: SettingKind, under: String? = null) = Setting(id, say(title), kind, under?.let { say(it) })

    private fun option(id: String, title: String) = SettingOption(id, say(title))

    private fun page(id: String, title: Say, vararg groups: SettingsGroup) = SettingsPage(id, title, groups.toList())

    private fun group(title: String?, vararg items: Setting, under: String? = null) =
        SettingsGroup(title?.let { say(it) }, items.toList(), under?.let { say(it) })

    val models =
        listOf(
            ModelGroup("openai-oauth", "OpenAI OAuth", listOf(ModelName("a", "GPT-6.3 Astra", EFFORTS), ModelName("b", "GPT-6.2 Astra", EFFORTS))),
            ModelGroup("anthropic-oauth", "Anthropic OAuth", listOf(ModelName("c", "Claude Opus 5.6", EFFORTS), ModelName("d", "Claude Haiku 5.5"))),
            ModelGroup("ollama", "Ollama", listOf(ModelName("e", "qwen4-coder:70b-instruct-q5_K_M"))),
        )

    val manyModels = models + ModelGroup("openrouter", "OpenRouter", List(40) { ModelName("m$it", "Model ${it + 1}") })

    private fun further(id: String, title: String) = item(id, title, SettingKind.Further(id))

    val home =
        page(
            "",
            say("Settings"),
            group(
                null,
                further("general", "General"),
                further("auto", "Auto mode"),
                further("commands", "Command permissions"),
                further("ultracode", "Ultracode"),
                further("instructions", "Instructions"),
                further("agents", "Agents"),
                further("mcp", "MCP"),
                further("skills", "Skills"),
                further("plugins", "Plugins"),
                further("notifications", "Notifications"),
            ),
        )

    private val rules =
        said(
            "npm이나 cargo로 이 프로젝트의 테스트를 돌리는 일\nfeature/ 로 시작하는 브랜치에 푸시하는 일",
            "Tests dieses Projekts mit npm oder cargo ausführen\nAuf Branches pushen, die mit feature/ beginnen",
        )

    private fun texts(id: String, title: String, text: String, usual: String? = null, under: String? = null) =
        item(id, title, SettingKind.Written(text, lines = true, usual = usual), under)

    private val newer = "C:\\Program Files\\PowerShell\\7\\pwsh.exe"
    private val bundled = "C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"

    val general =
        page(
            "general",
            say("General"),
            group(
                "Running commands",
                item(
                    "command",
                    "Shell program",
                    SettingKind.OneOf(
                        "coy-bash",
                        listOf(
                            SettingOption("", say("Chosen automatically"), own(newer)),
                            SettingOption("coy-bash", say("Coy's Bash"), say("Included in Coy, with grep, find, sed, awk and other Unix tools.")),
                            SettingOption(newer, own("PowerShell"), own(newer)),
                            SettingOption(bundled, own("Windows PowerShell"), own(bundled)),
                        ),
                    ),
                    "A change between PowerShell and Bash applies to new sessions.",
                ),
            ),
        )

    val quiet =
        page(
            "notifications/pc",
            say("Notifications"),
            group(
                "Quiet hours",
                item("enabled", "Use quiet hours", SettingKind.Switch(true), "In these hours Coy shows no notification and does not flash the taskbar."),
                item("start", "Quiet hours start", SettingKind.Time("22:00")),
                item("end", "Quiet hours end", SettingKind.Time("08:00")),
            ),
        )

    val denial = "Say what was blocked and why, in one sentence. Do not suggest a way around it."

    val auto =
        page(
            "auto",
            say("Auto mode"),
            group(
                null,
                item(
                    "enabled",
                    "Auto mode",
                    SettingKind.Switch(true),
                    "A model of your choice reads each tool call and applies your rules. Each check is one more request to its provider, " +
                        "with the call's arguments and your latest messages.",
                ),
            ),
            group(
                "Judges and rules",
                item("stages", "How calls are judged", SettingKind.OneOf("2", listOf(option("1", "One judge"), option("2", "Two judges")))),
            ),
            group(
                "First judge",
                item("firstJudge", "Model", SettingKind.AModel(null, say("Use the second judge's"))),
                item(
                    "answer",
                    "How it answers",
                    SettingKind.OneOf("probability", listOf(option("words", "Yes or no"), option("probability", "Probability"))),
                    "Decision models such as Jev answer with nothing but a probability.",
                ),
                item(
                    "passUpToPercent",
                    "Let through up to",
                    SettingKind.Number(80, 0, 100),
                    "How likely it may be that a rule applies. A call above it goes to the second judge.",
                ),
                under = "It answers one question, and its provider receives the call's arguments. When it cannot answer, the second judge decides.",
            ),
            group(
                "Second judge",
                item("judge", "Model", SettingKind.AModel(ModelChoice("openai-oauth", "a", "high"), null)),
                item(
                    "onJudgeFailure",
                    "When a check fails",
                    SettingKind.OneOf("allow", listOf(option("allow", "Go on as usual"), option("block", "Block the call"))),
                    "The model does not answer in time, refuses, or its quota is spent.",
                ),
                texts("denialAnswer", "How it words a denial", "", denial, "You and the agent both read it. Coy adds what the agent may do next."),
            ),
            group(
                "Rules",
                texts("environment", "What it should know", "", under = "Facts about your machines, repositories and services."),
                texts("allow", "Allow", rules, under = "It may let these through, and answer in your place where you would be asked."),
                texts("softDeny", "Block unless I asked", "", under = "It blocks these unless your messages clearly asked for them."),
                texts("hardDeny", "Always block", "git push --force", under = "It blocks these whatever the conversation says."),
                under = "One rule a line, in your own words. A call that no rule covers goes on.",
            ),
        )

    private fun list(id: String, title: String, about: String, know: String, second: Say?, vararg entries: Entry) =
        group(null, item(id, title, SettingKind.Listed(entries.toList(), say("Command"), second, code = true), about), under = know)

    fun commands(more: Int = 0) = page(
        "commands",
        say("Command permissions"),
        list(
            "allow",
            "Allowed commands",
            "They run without an approval and without auto mode. If a line has several commands, all of them have to be on the list.",
            "Coy still blocks a few commands that would destroy the system, such as one that wipes a disk. A line that cannot be taken apart " +
                "into its commands goes the usual way.",
            null,
            Entry("npm test"),
            Entry("cargo nextest run --workspace --no-fail-fast --config-file .config/nextest.toml"),
            Entry("git status"),
            *Array(more) { Entry("npm run task-${it + 1}") },
        ),
        list(
            "deny",
            "Forbidden commands",
            "They are blocked without an approval and without auto mode. If one of several commands in a line is on the list, none runs.",
            "A script or npm run can run anything, and the line does not show it. Neither list sees what runs that way.",
            say("Message for the agent"),
            FORCED,
            Entry("rm -rf"),
        ),
    )

    fun agent(model: Boolean = true) = page(
        "agents/reviewer",
        own("Reviewer"),
        group(
            null,
            Setting(
                "enabled",
                say("Turn on {{name}}", "name" to "Reviewer"),
                SettingKind.Switch(true),
                say("Reads code and changes, and reports what is wrong. It does not edit files."),
            ),
            item(
                "model",
                "Model",
                SettingKind.AModel(ModelChoice("openai-oauth", "a", "high").takeIf { model }, say("The model of the conversation")),
            ),
            item(
                "fallback",
                "Fallback model",
                SettingKind.AModel(null, say("None")),
                if (model) "Used in place of the model when that one is not available." else "Pick a model for this agent first.",
            ).copy(enabled = model),
            texts("body", "Instructions", INSTRUCTIONS, under = "Instructions that define how this agent works."),
            item("reset", "Reset to defaults", SettingKind.Press(danger = true)).copy(
                asks =
                    Confirms(
                        say("Reset to default?"),
                        say("{{name}} instructions return to the built-in text. Your edits are removed.", "name" to "Reviewer"),
                        say("Reset"),
                        danger = true,
                    ),
            ),
        ),
    )

    val agents =
        page(
            "agents",
            say("Agents"),
            group(
                "Sub-agents",
                Setting("a", own("Worker"), SettingKind.Further("agents/worker", say("On")), say("Makes changes: features, fixes and tests.")),
                Setting(
                    "b",
                    own("Reviewer"),
                    SettingKind.Further("agents/reviewer", say("Off")),
                    say("Reads code and changes, and reports what is wrong. It does not edit files."),
                ),
                under =
                    "A sub-agent is a helper that takes on part of a task, works on it separately and reports back. Coy uses only those that are on.",
            ),
        )

    val server =
        page(
            "mcp/new",
            say("Add MCP server"),
            group(
                null,
                item(
                    "name",
                    "Name",
                    SettingKind.Written("", lines = false),
                    "Letters a to z, digits, dots, hyphens and underscores. It cannot be changed later.",
                ),
                item("url", "Address", SettingKind.Written("", lines = false, code = true)),
                item(
                    "command",
                    "Command",
                    SettingKind.Written("", lines = false, code = true),
                    "The program that starts the server. You can paste a whole command line.",
                ),
                item("add", "Add MCP server", SettingKind.Press()),
            ),
        ).copy(draft = true)

    val notSaved = say("The setting could not be saved.")

    companion object {
        val EFFORTS = listOf("low", "medium", "high", "xhigh")
        val FORCED = Entry("git push --force", "Use --force-with-lease, and only on a branch of your own.")
        const val INSTRUCTIONS = "Read the change before you judge it.\nName the file and the line of each finding, and say what goes wrong there."
        private val KOREAN by lazy { catalog("ko") }
        private val GERMAN by lazy { catalog("de") }

        private fun catalog(language: String): Map<String, String> {
            val words = HashMap<String, String>()
            for (folder in listOf("coy", "locales")) {
                val all = JSONObject(File("../../../desktop/assets/i18n/$folder/$language.json").readText())
                all.keys().forEach { words[it] = all.getString(it) }
            }
            return words
        }
    }
}

private val INSTRUCTIONS_LONG = List(40) { "${it + 1}. ${ConfigShown.INSTRUCTIONS.lines()[it % 2]}" }.joinToString("\n")

/** The pages of the computer's settings, and what opens over them. */
internal val CONFIG: Map<String, Screen> =
    linkedMapOf(
        "config" to config { ConfigState.There(home) },
        "config-auto" to config { ConfigState.There(auto) },
        "config-commands" to config { ConfigState.There(commands()) },
        "config-commands-many" to config { ConfigState.There(commands(more = 30)) },
        "config-agents" to config { ConfigState.There(agents) },
        "config-agent" to config { ConfigState.There(agent()) },
        "config-agent-follows" to config { ConfigState.There(agent(model = false)) },
        "config-refused" to
            config {
                val switched = NotTaken(SettingChange.On(false), notSaved)
                ConfigState.There(auto, refused = mapOf("enabled" to switched, "stages" to NotTaken(SettingChange.Chosen("1"), notSaved)))
            },
        "config-refused-list" to
            config { ConfigState.There(commands(), refused = mapOf("allow" to NotTaken(SettingChange.Entries(emptyList()), notSaved))) },
        "config-form" to config { ConfigState.There(server) },
        "config-form-typing" to typing { ConfigState.There(server) },
        "config-options" to config(Opened("onJudgeFailure")) { ConfigState.There(auto) },
        "config-general" to config { ConfigState.There(general) },
        "config-shells" to config(Opened("command")) { ConfigState.There(general) },
        "config-quiet" to config { ConfigState.There(quiet) },
        "config-time" to config(Opened("start")) { ConfigState.There(quiet) },
        "config-number" to config(Opened("passUpToPercent")) { ConfigState.There(auto) },
        "config-model" to config(Opened("model")) { ConfigState.There(agent()) },
        "config-model-many" to config(Opened("model"), { manyModels }) { ConfigState.There(agent()) },
        "config-entry" to config(Opened("deny", ConfigShown.FORCED)) { ConfigState.There(commands()) },
        "config-entry-new" to config(Opened("allow")) { ConfigState.There(commands()) },
        "config-editor" to config(Opened("body")) { ConfigState.There(agent()) },
        "config-editor-typing" to
            typing(Opened("body")) { ConfigState.There(agent(), refused = mapOf("body" to NotTaken(SettingChange.Text(INSTRUCTIONS_LONG), notSaved))) },
        "config-editor-usual" to config(Opened("denialAnswer")) { ConfigState.There(auto) },
        "config-away" to config(link = { LinkWords(gone, advice, again = true) }) { ConfigState.There(agent()) },
        "config-away-first" to config(link = { LinkWords(gone, advice, again = true) }) { ConfigState.Loading },
        "config-old" to config { ConfigState.OldComputer },
        "config-gone" to config { ConfigState.Gone },
        "config-unread" to config { ConfigState.Refused(notSaved) },
    )

private fun typing(first: Opened? = null, state: ConfigShown.() -> ConfigState): Screen = { shown, wide ->
    OverKeyboard {
        config(first, state = state)(shown, wide)
    }
}

private fun config(
    first: Opened? = null,
    models: ConfigShown.() -> List<ModelGroup> = { this.models },
    link: Shown.() -> LinkWords? = { null },
    state: ConfigShown.() -> ConfigState,
): Screen = { shown, wide ->
    val pages = remember { ConfigShown(shown.korean) }
    val screen =
        @Composable {
            ConfigScreen(
                remember { pages.state() },
                null,
                shown.name,
                remember { pages.models() },
                ConfigActions(),
                link = shown.link(),
                first = first,
            )
        }
    val home = remember { shown.homeNow() }
    if (wide) Panes({ HomeScreen(home, taskOf(home), HomeActions()) }, screen) else screen()
}
