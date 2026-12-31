package dev.dkk115.coy.ui.conversation

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.platform.LocalResources
import dev.dkk115.coy.R
import dev.dkk115.coy.ui.side.besideIn
import dev.dkk115.coy.words.text
import kotlinx.coroutines.flow.drop

/**
 * What can be given in the field after a slash instead of a message, in the names of the desktop (`commands.rs`): those that the phone has a
 * place for. [page] is one of the settings of the computer. What is left of a plan has no page here and stands with the context, so `/usage`
 * leads there.
 */
internal enum class Command(val about: Int, val names: List<String>, val page: String? = null) {
    New(R.string.new_task, listOf("new")),
    Model(R.string.command_model, listOf("model")),
    Effort(R.string.command_effort, listOf("effort")),
    Ultracode(R.string.command_ultracode, listOf("ultracode")),
    Goal(R.string.goal_set, listOf("goal")),
    Side(R.string.side_chat, listOf("btw", "side")),
    Compact(R.string.command_compact, listOf("compact")),
    Clear(R.string.command_clear, listOf("clear")),
    Context(R.string.context_usage, listOf("context", "usage")),
    Archived(R.string.archived_tasks, listOf("archived", "archive")),
    Settings(R.string.command_settings, listOf("settings", "setting", "config"), ""),
    Instructions(R.string.command_instructions, listOf("instructions"), "instructions"),
    AutoMode(R.string.auto_mode, listOf("automode", "auto-mode"), "auto"),
    Permissions(R.string.command_permissions, listOf("permissions", "allow", "deny"), "commands"),
    Mcp(R.string.command_mcp, listOf("mcp"), "mcp"),
    Agents(R.string.command_agents, listOf("agents"), "agents"),
    Skills(R.string.start_skills, listOf("skills"), "skills"),
    Plugins(R.string.command_plugins, listOf("plugins"), "plugins"),
    Hooks(R.string.hooks, listOf("hooks")),
    Notifications(R.string.notifications, listOf("notifications"), "notifications"),
    ;

    val shown: String get() = "/${names.first()}"

    /** It reaches far: from the list it is only written out, and sending it does it. */
    val typed: Boolean get() = this == Clear
}

/** A text that is a command and no message. */
internal sealed interface Given {
    /** With what was written behind its name, where it takes that. */
    data class Known(val command: Command, val words: String = "") : Given

    /** A mistyped one must not reach the agent as a message. */
    data class Unknown(val name: String) : Given
}

internal fun Char.inName() = this in 'a'..'z' || this in 'A'..'Z' || this in '0'..'9' || this == '-' || this == '_'

/**
 * The command that [text] is. A line of a slash and one word is one, known or not. A path is none, for it has a second slash or stands before
 * more than a word, and neither is the command of a plugin, which the computer reads (`/demo:db:migrate`).
 */
internal fun commandIn(text: CharSequence): Given? {
    besideIn(text)?.let { return Given.Known(Command.Side, it) }
    val all = text.trim()
    if (!all.startsWith('/')) return null
    val name = all.drop(1).takeWhile { !it.isWhitespace() }.toString()
    val words = all.drop(1 + name.length).trim().toString()
    if (name.isEmpty() || !name.all { it.inName() }) return null
    val command = Command.entries.find { name.lowercase() in it.names }
    return when {
        words.isEmpty() -> command?.let { Given.Known(it) } ?: Given.Unknown(name)
        command == Command.Goal -> Given.Known(command, words)
        else -> null
    }
}

/** What follows the slash while a command is typed; null when the text is something else. A space after it ends it, and the list with it. */
internal fun slashIn(text: CharSequence): String? {
    val word = text.trimStart()
    if (!word.startsWith('/')) return null
    return word.drop(1).toString().takeIf { typed -> typed.all { it.inName() || it == '.' || it == ':' } }
}

/** Those that [typed] may become, by the start of any of their names. */
internal fun List<Command>.that(typed: String): List<Command> = filter { command -> command.names.any { it.startsWith(typed, ignoreCase = true) } }

/** What becomes of a command in the field: it is given, and the field is empty then; or it stays there, with why ([refused]). */
@Stable
internal class Giving(val commands: Commands, private val typed: () -> Given?, private val give: (Given) -> String?) {
    var refused by mutableStateOf<String?>(null)
        private set

    /** Whether the text was a command, and is done with. False: it is a message, or a question for the side chat, which goes its own way. */
    fun gives(): Boolean {
        val given = typed()?.takeUnless { it is Given.Known && it.command == Command.Side } ?: return false
        refused = give(given)
        return true
    }

    /** What came of a command that has gone, for as long as nothing else is typed. */
    fun tell(words: String) {
        refused = words
    }

    fun read() {
        refused = null
    }
}

/** [first]: what is said of a command that needs a conversation, where there is none yet. */
@Composable
internal fun rememberGiving(field: TextFieldState?, offered: List<Command>, give: (Command, String) -> Unit, first: Boolean = false): Giving {
    val resources = LocalResources.current
    val gives by rememberUpdatedState(give)
    val giving =
        remember(field, offered, first, resources) {
            val touched = { command: Command ->
                if (command.typed) {
                    // The space closes the list.
                    field?.setTextAndPlaceCursorAtEnd("${command.shown} ")
                } else {
                    field?.clearText()
                    gives(command, "")
                }
                Unit
            }
            Giving(Commands(offered, touched), { field?.let { commandIn(it.text) } }) { given ->
                when {
                    given is Given.Unknown -> {
                        resources.text(R.string.command_unknown, given.name)
                    }

                    // A new task is begun there already, and the list does not offer it.
                    given is Given.Known && (given.command in offered || (first && given.command == Command.New)) -> {
                        field?.clearText()
                        gives(given.command, given.words)
                        null
                    }

                    else -> {
                        resources.text(if (first) R.string.command_first else R.string.command_not_now)
                    }
                }
            }
        }
    // It was about what stood there.
    LaunchedEffect(giving) { if (field != null) snapshotFlow { field.text.toString() }.drop(1).collect { giving.read() } }
    return giving
}
