package dev.dkk115.coy.words

import android.content.res.Resources
import dev.dkk115.coy.R
import dev.dkk115.coy.model.HookFailure
import dev.dkk115.coy.model.HookMoment
import dev.dkk115.coy.model.HookPage
import dev.dkk115.coy.model.HookQuiet
import dev.dkk115.coy.model.HookRow
import dev.dkk115.coy.model.HookRule
import dev.dkk115.coy.model.HookRuns

// What the hooks of a computer are called, in the words of the desktop (`hooks_panel/words.rs`). Somebody who never wrote a hook has to
// understand when one runs: its name in the file stands only where the hook is opened.

/** When it runs. A moment that Coy does not have goes by its name in the file. */
fun Resources.whenRuns(row: HookRow): String = wordsOf(row.moment)?.let { text(it) } ?: row.event

internal fun wordsOf(moment: HookMoment): Int? = when (moment) {
    HookMoment.BeforeTool -> R.string.when_before_tool
    HookMoment.AfterTool -> R.string.when_after_tool
    HookMoment.ToolFailed -> R.string.when_tool_failed
    HookMoment.AfterTools -> R.string.when_after_tools
    HookMoment.MessageSent -> R.string.when_message_sent
    HookMoment.TurnEnds -> R.string.when_turn_ends
    HookMoment.TurnFails -> R.string.when_turn_fails
    HookMoment.AgentStarts -> R.string.when_agent_starts
    HookMoment.AgentEnds -> R.string.when_agent_ends
    HookMoment.ConversationOpens -> R.string.when_conversation_opens
    HookMoment.ConversationCloses -> R.string.when_conversation_closes
    HookMoment.BeforeCompaction -> R.string.when_before_compaction
    HookMoment.AfterCompaction -> R.string.when_after_compaction
    HookMoment.FolderChanges -> R.string.when_folder_changes
    HookMoment.Unknown -> null
}

/** What it is, where that is no program. Of a rule it is all there is to say, and of a question to a model what it costs. */
internal fun kindOf(runs: HookRuns): Int? = when (runs) {
    is HookRuns.Program -> {
        null
    }

    is HookRuns.Address -> {
        R.string.hook_address
    }

    is HookRuns.Tool -> {
        R.string.hook_tool
    }

    is HookRuns.Question -> {
        R.string.hook_model
    }

    is HookRuns.Rule -> {
        when (runs.action) {
            HookRule.Allow -> R.string.hook_allows
            HookRule.Ask -> R.string.hook_asks
            HookRule.Refuse -> R.string.hook_refuses
            HookRule.Change -> R.string.hook_changes
        }
    }
}

/** All that is written of what runs; null of a rule. */
val HookRuns.line: String?
    get() =
        when (this) {
            is HookRuns.Program -> line
            is HookRuns.Address -> line
            is HookRuns.Tool -> line
            is HookRuns.Question -> line
            is HookRuns.Rule -> null
        }

/** What runs, as short as it can be told from others. [code]: it stands so in the file, and is no word of the app. */
data class Ran(val words: String, val code: Boolean)

fun Resources.ran(runs: HookRuns): Ran {
    // That a model is asked each time is to be seen before what it is asked.
    val name =
        when (runs) {
            is HookRuns.Program -> runs.name.ifEmpty { runs.line }
            is HookRuns.Question -> ""
            else -> runs.line.orEmpty()
        }
    return if (name.isEmpty()) Ran(kindOf(runs)?.let { text(it) }.orEmpty(), code = false) else Ran(name, code = true)
}

/** What a screen reader calls a hook and its switch: the moment, the program and what it is for. */
fun Resources.heard(row: HookRow): String = listed(listOfNotNull(whenRuns(row), ran(row.runs).words.ifEmpty { null }, row.matcher))

/** Why it does not run although it is on. */
internal fun wordsOf(quiet: HookQuiet): Int = when (quiet) {
    HookQuiet.AllOff -> R.string.hooks_none_runs
    HookQuiet.Unanswered -> R.string.hook_unanswered
    HookQuiet.Refused -> R.string.hook_folder_no
    HookQuiet.PluginOff -> R.string.hooks_plugin_off
    HookQuiet.OtherSystem -> R.string.hook_other_system
    HookQuiet.OffInFile -> R.string.hook_off_in_file
    HookQuiet.UnknownMoment -> R.string.hook_unknown_event
    HookQuiet.Nobody -> R.string.hook_nobody
}

/** The same on its row, where only what is unusual stands: what holds for all of them is said once, over them. */
internal fun ownReason(quiet: HookQuiet?): Int? = when (quiet) {
    HookQuiet.OtherSystem, HookQuiet.OffInFile, HookQuiet.UnknownMoment -> wordsOf(quiet)
    HookQuiet.AllOff, HookQuiet.Unanswered, HookQuiet.Refused, HookQuiet.PluginOff, HookQuiet.Nobody, null -> null
}

/** So many agents are named where a line must not grow. */
private const val NAMED_AGENTS = 3

/** For which agents alone a hook runs, by the [names] of their ids; null for all. In [short] the first of them, and how many more there are. */
fun Resources.onlyFor(agents: List<String>?, names: Map<String, String>, short: Boolean): String? {
    if (agents == null) return null
    if (agents.isEmpty()) return text(R.string.hook_nobody)
    val all = agents.map { names[it] ?: it }
    // To write that there is one more takes as much room as its name.
    val shown = if (short && all.size > NAMED_AGENTS + 1) all.take(NAMED_AGENTS) else all
    val listed = listed(shown)
    return text(R.string.hook_agents, if (shown.size == all.size) listed else text(R.string.names_more, listed, all.size - shown.size))
}

/** Why a change was not made; null where nothing is to be said, for the next look at the computer shows how it stands. */
fun Resources.notMade(why: HookFailure): String? = when (why) {
    is HookFailure.Refused -> notMade(why.reason)
    HookFailure.Away -> text(R.string.not_connected)
    HookFailure.OldComputer, HookFailure.Failed -> text(R.string.setting_not_saved)
    HookFailure.Busy, HookFailure.Unknown -> null
}

/** The same with the [reason] that the computer gives. */
fun Resources.notMade(reason: String): String = listOf(text(R.string.setting_not_saved), reason).filter { it.isNotBlank() }.joinToString(" ")

/** How the hooks of a computer stand, in the line that leads to them. */
fun Resources.standing(page: HookPage): String {
    val rows = page.groups.flatMap { it.rows }
    val off = rows.count { !it.switch.on }
    return when {
        !page.all.on -> text(R.string.turned_off)
        rows.isEmpty() -> text(R.string.hooks_none)
        off == 0 -> counted(R.plurals.hooks_count, rows.size)
        else -> listed(listOf(counted(R.plurals.hooks_count, rows.size), counted(R.plurals.hooks_off, off)))
    }
}
