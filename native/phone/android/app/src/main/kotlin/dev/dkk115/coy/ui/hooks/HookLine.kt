package dev.dkk115.coy.ui.hooks

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.HookFailure
import dev.dkk115.coy.model.HookQuiet
import dev.dkk115.coy.model.HookRow
import dev.dkk115.coy.ui.conversation.Piece
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Fact
import dev.dkk115.coy.ui.parts.Facts
import dev.dkk115.coy.ui.parts.NOT_NOW
import dev.dkk115.coy.ui.parts.OnOff
import dev.dkk115.coy.ui.parts.Pressable
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.largeText
import dev.dkk115.coy.ui.parts.withoutDisguise
import dev.dkk115.coy.ui.settings.UNDER_WAY_MS
import dev.dkk115.coy.ui.settings.rememberLasting
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.heard
import dev.dkk115.coy.words.kindOf
import dev.dkk115.coy.words.line
import dev.dkk115.coy.words.notMade
import dev.dkk115.coy.words.onlyFor
import dev.dkk115.coy.words.ownReason
import dev.dkk115.coy.words.ran
import dev.dkk115.coy.words.text
import dev.dkk115.coy.words.whenRuns
import dev.dkk115.coy.words.wordsOf

/** It is on, and nothing keeps it from running. */
internal val HookRow.works: Boolean get() = switch.on && quiet == null

/** When a hook runs, and behind that what it is for. */
@Composable
internal fun Moment(row: HookRow, style: TextStyle, modifier: Modifier = Modifier, ink: Color = Color.Unspecified) {
    val moment = Fact(LocalResources.current.whenRuns(row), ink, givesWay = false)
    val matcher = row.matcher?.let { Fact(withoutDisguise(it), Coy.colors.muted, weight = Type.body.fontWeight) }
    Facts(listOfNotNull(moment, matcher), modifier, style = style, lines = if (largeText) 4 else 2)
}

/** What runs, on one line where it is a name of a program or an address. [words]: the look of what is no such name. */
@Composable
internal fun Runs(row: HookRow, modifier: Modifier = Modifier, words: TextStyle = Type.body) {
    val ran = LocalResources.current.ran(row.runs)
    if (ran.code) {
        Text(withoutDisguise(ran.words), modifier, color = Coy.colors.muted, style = Type.code, maxLines = 1, overflow = TextOverflow.Ellipsis)
    } else {
        Text(ran.words, modifier, color = Coy.colors.muted, style = words.breaking)
    }
}

/** Why a change was not made: that it never got there ([failed]), or what the computer [refused] before, which stays with the hook until then. */
@Composable
internal fun NotMade(refused: String?, failed: HookFailure?, modifier: Modifier = Modifier) {
    val resources = LocalResources.current
    val why = failed?.let(resources::notMade) ?: refused?.let(resources::notMade) ?: return
    Text(why, modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = Coy.colors.danger, style = Type.body.breaking)
}

/**
 * A hook in the list: its text opens it, and its switch is a place of its own at the end. [enabled]: the switch can be turned now, that is the
 * computer is there and not all hooks are off.
 */
@Composable
internal fun HookLine(row: HookRow, enabled: Boolean, failed: HookFailure?, onOpen: () -> Unit, onSwitch: (Boolean) -> Unit, modifier: Modifier = Modifier) {
    val colors = Coy.colors
    val heard = LocalResources.current.heard(row)
    Row(modifier.fillMaxWidth()) {
        Pressable(onOpen, Modifier.weight(1f).semantics { role = Role.Button }, says = text(R.string.details)) {
            Column(
                Modifier.fillMaxWidth().heightIn(min = LEAST).padding(start = 14.dp, end = 6.dp, top = 10.dp, bottom = 10.dp),
                Arrangement.spacedBy(2.dp, Alignment.CenterVertically),
            ) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Moment(row, Type.entry.breaking, Modifier.weight(1f, fill = false), if (row.works) colors.text else colors.muted)
                    if (row.isNew && !largeText) NewMark()
                }
                // Beside a large text it would leave that no room.
                if (row.isNew && largeText) NewMark()
                Runs(row)
                ownReason(row.quiet)?.let { Text(text(it), color = colors.text, style = Type.meta.breaking) }
                NotMade(row.switch.refused, failed)
            }
        }
        val changing = row.switch.isChanging
        val busy = rememberLasting(changing && enabled, UNDER_WAY_MS)
        Box(
            Modifier
                .width(SWITCH)
                .heightIn(min = LEAST)
                // One change of it at a time gets through.
                .toggleable(row.switch.on, enabled, role = Role.Switch) { if (!changing) onSwitch(it) }
                .semantics { contentDescription = heard }
                .padding(end = 14.dp)
                .alpha(if (enabled) 1f else NOT_NOW),
            Alignment.CenterEnd,
        ) { OnOff(row.switch.on, busy, acts = row.works) }
    }
}

/** As high as two lines of text with the room around them, and the switch in the middle of that also where there are more. */
private val LEAST = 65.dp
private val SWITCH = 76.dp

@Composable
private fun NewMark() = Text(
    text(R.string.hook_new),
    Modifier.clip(CircleShape).background(Coy.colors.plate).padding(horizontal = 8.dp, vertical = 2.dp),
    color = Coy.colors.muted,
    style = Type.meta,
    maxLines = 1,
)

/** All that there is to know of a hook. [owner]: whose it is. [agents]: what the agents are called, by their ids. */
@Composable
internal fun HookDetail(row: HookRow, owner: String?, agents: Map<String, String>, modifier: Modifier = Modifier) {
    val colors = Coy.colors
    val resources = LocalResources.current
    Column(
        modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Edge).padding(top = 18.dp, bottom = 24.dp),
        Arrangement.spacedBy(14.dp),
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(resources.whenRuns(row), Modifier.semantics { heading() }, style = Type.title)
            if (owner != null) Text(owner, color = colors.muted, style = Type.body.breaking)
        }
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            kindOf(row.runs)?.let { Text(text(it), style = Type.body.breaking) }
            row.runs.line?.takeIf { it.isNotEmpty() }?.let { Piece(it, facts = listOf(withoutDisguise(it))) }
        }
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Named(text(R.string.hook_event), row.event)
            row.matcher?.let { Named(text(R.string.hook_for), withoutDisguise(it)) }
        }
        val says =
            listOfNotNull(
                // That nobody has its plugin is why it does not run, and is said once.
                resources.onlyFor(row.agents, agents, short = false).takeIf { row.quiet != HookQuiet.Nobody },
                text(R.string.hook_some_models).takeIf { row.byModel },
                row.quiet?.let { text(wordsOf(it)) },
            )
        if (says.isNotEmpty()) {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) { says.forEach { Text(it, style = Type.body.breaking) } }
        }
    }
}

/** A name from the file, beside what it is; below that in a large text. */
@Composable
private fun Named(name: String, value: String) {
    val names = @Composable { modifier: Modifier -> Text(name, modifier, color = Coy.colors.muted, style = Type.body) }
    val values = @Composable { modifier: Modifier -> SelectionContainer(modifier) { Text(value, style = Type.code.copy(lineHeight = Type.body.lineHeight)) } }
    if (largeText) {
        Column(Modifier.semantics(mergeDescendants = true) {}) {
            names(Modifier)
            values(Modifier)
        }
    } else {
        Row(Modifier.semantics(mergeDescendants = true) {}, Arrangement.spacedBy(12.dp)) {
            names(Modifier.width(88.dp))
            values(Modifier.weight(1f))
        }
    }
}

/** The whole line of a hook under its moment, for whoever is to answer for it. */
@Composable
internal fun WholeHook(row: HookRow, modifier: Modifier = Modifier) {
    val line = row.runs.line
    val shown = remember(line) { line?.let(::withoutDisguise) }
    Column(modifier.fillMaxWidth().semantics(mergeDescendants = true) {}, Arrangement.spacedBy(2.dp)) {
        Moment(row, Type.label)
        kindOf(row.runs)?.let { Text(text(it), color = Coy.colors.muted, style = Type.meta.breaking) }
        if (!shown.isNullOrEmpty()) Text(shown, color = Coy.colors.muted, style = Type.code)
    }
}
