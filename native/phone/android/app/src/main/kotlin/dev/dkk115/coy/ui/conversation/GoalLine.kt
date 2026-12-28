package dev.dkk115.coy.ui.conversation

import android.content.res.Resources
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Goal
import dev.dkk115.coy.model.GoalAct
import dev.dkk115.coy.model.GoalState
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Choices
import dev.dkk115.coy.ui.parts.Confirming
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Fact
import dev.dkk115.coy.ui.parts.Facts
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.InnerShape
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.Pressable
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.facts
import dev.dkk115.coy.ui.parts.rememberNow
import dev.dkk115.coy.ui.settings.Framed
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.elapsed
import dev.dkk115.coy.words.text
import kotlinx.coroutines.delay

// The goal of a conversation: one line over the field, and the sheet that it opens. The desktop has the same in `goal_strip.rs`.

/** What a person does with the goal of a conversation. [set] sets one or changes it, for so many minutes at most or without a limit. */
@Immutable
data class GoalActions(
    val act: (GoalAct) -> Unit = {},
    val set: (words: String, minutes: Int?) -> Unit = { _, _ -> },
    /** Sends a message: the agent waits for one, and the computer starts no turn by itself. */
    val goOn: (words: String) -> Unit = {},
)

/** What is known beside the goal. [there]: the computer is. [rests]: neither a turn goes on nor anything that it waits for. [refused]: the last act. */
@Immutable
data class GoalAround(val there: Boolean, val rests: Boolean, val refused: Boolean = false)

/** Whether nobody is at the goal although it goes on: the agent ended a turn without doing anything, and the person has to write. */
@Composable
private fun rememberStill(goal: Goal, rests: Boolean): Boolean {
    var still by remember(rests) { mutableStateOf(false) }
    LaunchedEffect(rests) {
        if (rests) {
            delay(STANDS_STILL_MS)
            still = true
        }
    }
    return still && goal.state == GoalState.Active
}

private const val STANDS_STILL_MS = 2_500L

private fun Resources.standing(state: GoalState, still: Boolean): String = text(
    when (state) {
        GoalState.Active -> if (still) R.string.goal_still else R.string.goal_active
        GoalState.Paused -> R.string.goal_paused
        GoalState.Asks -> R.string.goal_asks
        is GoalState.Blocked -> R.string.goal_blocked
        GoalState.OutOfUsage -> R.string.goal_out_of_usage
        GoalState.OutOfTime -> R.string.goal_out_of_time
        GoalState.Reached -> R.string.goal_reached
    },
)

/** The time that it has taken, of the time that it may take. The limit alone would read as the time that it has taken. */
private fun Resources.worked(goal: Goal, now: Long): String? {
    val worked = elapsed(goal.worked(now)).ifEmpty { return null }
    return goal.limitMs?.takeIf { goal.lasts }?.let { "$worked / ${elapsed(it)}" } ?: worked
}

@Composable
private fun GoalMark(goal: Goal, still: Boolean, around: GoalAround) {
    val colors = Coy.colors
    when (goal.state) {
        GoalState.Active -> if (around.there && !still && !around.rests) WorkingMark(size = 16.dp) else Glyph(Icons.Goal, size = 17.dp, tint = colors.muted)
        GoalState.Paused -> Glyph(Icons.Goal, size = 17.dp, tint = colors.muted)
        GoalState.Reached -> Glyph(Icons.Check, size = 17.dp, tint = colors.success)
        else -> Glyph(Icons.Alert, size = 17.dp, tint = colors.warning)
    }
}

@Composable
internal fun GoalLine(goal: Goal, around: GoalAround, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val colors = Coy.colors
    val still = rememberStill(goal, around.rests)
    val state = LocalResources.current.standing(goal.state, still)
    Pressable(onClick, modifier.fillMaxWidth(), InnerShape) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = TouchSize).padding(horizontal = 10.dp),
            Arrangement.spacedBy(8.dp),
            Alignment.CenterVertically,
        ) {
            Box(Modifier.heightIn(min = 17.dp), Alignment.Center) { GoalMark(goal, still, around) }
            Facts(
                listOf(Fact(goal.words.replace('\n', ' '), givesWay = true), Fact(state, colors.muted, givesWay = false)),
                Modifier.weight(1f),
                style = Type.body,
                lines = 1,
            )
            Glyph(Icons.Unfold, Modifier.rotate(180f), 17.dp, colors.muted)
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun GoalSheet(goal: Goal?, around: GoalAround, actions: GoalActions, onClose: () -> Unit) {
    val colors = Coy.colors
    ModalBottomSheet(
        onDismissRequest = onClose,
        sheetState = rememberBottomSheetState(SheetValue.Hidden, enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded)),
        containerColor = if (colors.dark) colors.band else colors.base,
        scrimColor = colors.scrim,
        dragHandle = null,
    ) { GoalDetail(goal, around, actions, onClose) }
}

/** The goal as it stands, or the form for one: where there is none, and where the person changes it. */
@Composable
internal fun GoalDetail(goal: Goal?, around: GoalAround, actions: GoalActions, onClose: () -> Unit, writes: Boolean = goal == null) {
    var writing by rememberSaveable { mutableStateOf(writes) }
    Column(
        Modifier.fillMaxWidth().imePadding().verticalScroll(rememberScrollState()).padding(horizontal = Edge).padding(top = 18.dp, bottom = 20.dp),
        Arrangement.spacedBy(14.dp),
    ) {
        if (writing || goal == null) {
            GoalForm(goal?.takeIf { it.lasts }, around.there, { if (goal == null) onClose() else writing = false }) { words, minutes ->
                actions.set(words, minutes)
                onClose()
            }
        } else {
            GoalStanding(goal, around, actions, { writing = true }, onClose)
        }
        if (around.refused) Text(text(R.string.goal_refused), color = Coy.colors.danger, style = Type.body.breaking)
    }
}

@Composable
private fun GoalStanding(goal: Goal, around: GoalAround, actions: GoalActions, onEdit: () -> Unit, onClose: () -> Unit) {
    val colors = Coy.colors
    val resources = LocalResources.current
    val still = rememberStill(goal, around.rests)
    val now = rememberNow()
    var ends by remember { mutableStateOf(false) }
    val onAct = actions.act
    val message = text(R.string.goal_keep_on)
    if (ends) {
        Confirming(text(R.string.goal_end), text(R.string.goal_end_what), text(R.string.goal_end), {
            onAct(GoalAct.End)
            onClose()
        }, { ends = false })
    }
    Text(text(R.string.goal), Modifier.semantics { heading() }, style = Type.title)
    SelectionContainer { Text(goal.words, style = Type.reading) }
    val turns = goal.turns.takeIf { it > 0 }?.let { text(R.string.goal_turns, "$it") }
    Facts(facts(resources.standing(goal.state, still), turns, resources.worked(goal, now)), color = colors.muted, style = Type.body)
    val why =
        when (val state = goal.state) {
            is GoalState.Blocked -> state.why.ifEmpty { null }
            GoalState.OutOfTime -> text(R.string.goal_more_time)
            else -> null
        }
    if (why != null) Text(why, style = Type.body.breaking)
    if (!goal.lasts) {
        Act(text(R.string.goal_put_away), {
            onAct(GoalAct.PutAway)
            onClose()
        }, Modifier.fillMaxWidth(), enabled = around.there)
        return
    }
    Choices(ranked = false) {
        Act(text(R.string.goal_end), { ends = true }, enabled = around.there)
        Act(text(R.string.goal_edit), onEdit, enabled = around.there)
        when {
            still -> Act(text(R.string.goal_go_on), { actions.goOn(message) }, look = Look.Tinted, enabled = around.there)
            goal.state == GoalState.Active -> Act(text(R.string.goal_pause), { onAct(GoalAct.Pause) }, look = Look.Tinted, enabled = around.there)
            else -> Act(text(R.string.goal_resume), { onAct(GoalAct.Resume) }, look = Look.Tinted, enabled = around.there)
        }
    }
}

/** How long it may take, in minutes; 0 for as long as it needs. The last but one is a day, and the computer takes up to seven. */
private val LIMITS = listOf(30, 60, 3 * 60, 8 * 60, 24 * 60, 0)

/** What a new one gets: nobody has seen yet how it goes. */
private const val FIRST_LIMIT = 60

/** The longest that the computer takes. */
private const val LONGEST = 4_000

@Composable
private fun GoalForm(held: Goal?, there: Boolean, onCancel: () -> Unit, onSet: (String, Int?) -> Unit) {
    val colors = Coy.colors
    val resources = LocalResources.current
    val field = rememberTextFieldState(held?.words.orEmpty())
    val before = if (held == null) FIRST_LIMIT else held.limitMs?.let { (it / 60_000).toInt() } ?: 0
    var minutes by rememberSaveable { mutableIntStateOf(before) }
    val words = field.text.toString().trim()
    val tooLong = words.length > LONGEST
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(text(if (held == null) R.string.goal_set else R.string.goal_edit), Modifier.semantics { heading() }, style = Type.title)
        Text(text(R.string.goal_what), color = colors.muted, style = Type.body.breaking)
    }
    Framed(field, text(R.string.goal), text(R.string.goal_example), code = false, lines = 3)
    if (tooLong) Text(text(R.string.goal_too_long, "$LONGEST"), color = colors.danger, style = Type.body.breaking)
    Text(text(R.string.goal_limit), color = colors.muted, style = Type.label)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        for (limit in (listOf(before) + LIMITS).distinct().takeIf { before !in LIMITS } ?: LIMITS) {
            val name = if (limit == 0) text(R.string.goal_no_limit) else resources.elapsed(limit * 60_000L)
            LimitChip(name, limit == minutes) { minutes = limit }
        }
    }
    Choices {
        Act(text(R.string.cancel), onCancel)
        Act(
            text(if (held == null) R.string.goal_start else R.string.save),
            { onSet(words, minutes.takeIf { it > 0 }) },
            look = Look.Filled,
            enabled = there && words.isNotEmpty() && !tooLong,
        )
    }
}

@Composable
private fun LimitChip(name: String, chosen: Boolean, onClick: () -> Unit) {
    val colors = Coy.colors
    Box(Modifier.heightIn(min = TouchSize).selectable(chosen, role = Role.RadioButton, onClick = onClick), Alignment.Center) {
        Text(
            name,
            Modifier.clip(CircleShape).background(if (chosen) colors.fill else colors.plate).padding(horizontal = 14.dp, vertical = 8.dp),
            color = if (chosen) colors.onFill else colors.text,
            style = Type.label,
        )
    }
}
