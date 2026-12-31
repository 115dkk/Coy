package dev.dkk115.coy.ui.conversation

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Cache
import dev.dkk115.coy.model.ContextSize
import dev.dkk115.coy.model.ContextUse
import dev.dkk115.coy.model.Plan
import dev.dkk115.coy.model.PlanLimit
import dev.dkk115.coy.model.Uncleared
import dev.dkk115.coy.model.Uncompacted
import dev.dkk115.coy.ui.files.Bar
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Fact
import dev.dkk115.coy.ui.parts.Facts
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Hairline
import dev.dkk115.coy.ui.parts.IconAct
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.InnerShape
import dev.dkk115.coy.ui.parts.Pressable
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.calmAbout
import dev.dkk115.coy.ui.parts.largeText
import dev.dkk115.coy.ui.parts.rememberNow
import dev.dkk115.coy.ui.parts.withText
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.ageWords
import dev.dkk115.coy.words.amountName
import dev.dkk115.coy.words.amountWords
import dev.dkk115.coy.words.leftWords
import dev.dkk115.coy.words.limitName
import dev.dkk115.coy.words.resetWords
import dev.dkk115.coy.words.text
import dev.dkk115.coy.words.warningWords
import kotlinx.coroutines.launch

/** What the sheet about a conversation's use shows besides what is known of the conversation. */
@Immutable
data class UsageAsked(
    /** The computer is being asked what is left. */
    val asking: Boolean = false,
    /** It did not say. */
    val unread: Boolean = false,
    /** The size that was chosen was not taken. */
    val unset: Boolean = false,
    /** What was said so far can be put together now. */
    val compacts: Boolean = false,
    /** Since when that is on its way from here (epoch ms). The computer tells of it a moment later, and answers at its end. */
    val compactingSince: Long? = null,
    /** It goes on, whoever has asked for it. */
    val compacting: Boolean = compactingSince != null,
    val uncompacted: Uncompacted? = null,
    /** The context is being emptied. */
    val clearing: Boolean = false,
    /** Why it was not, until it is said. */
    val uncleared: Uncleared? = null,
    /** What was pressed about the cache was not done. */
    val unkept: Boolean = false,
)

@Immutable
data class UsageActions(
    /** The sheet comes up. */
    val look: () -> Unit = {},
    /** The person wants the provider asked anew. */
    val ask: () -> Unit = {},
    /** The context is to have so many tokens. */
    val size: (Long) -> Unit = {},
    /** Puts a summary in place of what was said so far. */
    val compact: () -> Unit = {},
    /** The person has read that it was not done. */
    val uncompactedRead: () -> Unit = {},
    val clear: () -> Unit = {},
    val unclearedRead: () -> Unit = {},
    /** Stops the renewal of the cache in this conversation, or takes it up again. */
    val cache: (Cache.Act) -> Unit = {},
)

/** The times that the sheet tells count in minutes. */
private const val EVERY_MS = 20_000L

/**
 * How full the context is, as a ring at the end of the bar, with a dot while a limit of the model in use is nearly used up. It leads to the
 * sheet that says all of it.
 */
@Composable
internal fun UsageRing(use: ContextUse?, plan: Plan?, onClick: () -> Unit, modifier: Modifier = Modifier) {
    if (use == null && plan == null) return
    val colors = Coy.colors
    val resources = LocalResources.current
    val now = rememberNow(EVERY_MS)
    val warning = remember(plan, now, resources) { resources.warningWords(plan, now) }
    val name = if (use == null) text(R.string.plan_limits) else text(R.string.context_percent, use.percent)
    val ink = if (use?.nearlyFull == true) colors.warning else colors.muted
    val track = colors.borderStrong
    val dot = colors.warning
    Box(modifier.size(TouchSize), Alignment.Center) {
        Box(
            Modifier
                .fillMaxSize()
                .clip(CircleShape)
                .clickable(role = Role.Button, onClick = onClick)
                .semantics { contentDescription = listOfNotNull(name, warning).joinToString(". ") },
            Alignment.Center,
        ) {
            Canvas(Modifier.size(21.dp.withText())) {
                val wide = size.minDimension * 0.15f
                val at = Offset(wide / 2, wide / 2)
                val round = Size(size.width - wide, size.height - wide)
                drawArc(track, 0f, 360f, useCenter = false, at, round, style = Stroke(wide))
                val full = 3.6f * (use?.percent?.coerceIn(0, 100) ?: 0)
                if (full > 0) drawArc(ink, -90f, full, useCenter = false, at, round, style = Stroke(wide, cap = StrokeCap.Round))
            }
        }
        // Beside the round that takes the touch, which would cut it off where the text is large.
        if (warning != null) {
            Canvas(Modifier.offset(x = 11.dp.withText(), y = (-11).dp.withText()).size(9.dp.withText())) { drawCircle(dot) }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun UsageSheet(use: ContextUse?, cache: Cache?, plan: Plan?, asked: UsageAsked, actions: UsageActions, onClose: () -> Unit) {
    val colors = Coy.colors
    val sheet = rememberBottomSheetState(SheetValue.Hidden, enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded))
    val scope = rememberCoroutineScope()
    ModalBottomSheet(
        onDismissRequest = onClose,
        sheetState = sheet,
        containerColor = if (colors.dark) colors.band else colors.base,
        scrimColor = colors.scrim,
        dragHandle = null,
    ) {
        // It goes as it does when the person draws it down, and not from one moment to the next.
        UsageDetail(use, cache, plan, asked, actions) { scope.launch { sheet.hide() }.invokeOnCompletion { onClose() } }
    }
}

/** [sized]: with the sizes shown. [tight]: the size that the person is being warned of. */
@Composable
internal fun UsageDetail(
    use: ContextUse?,
    cache: Cache?,
    plan: Plan?,
    asked: UsageAsked,
    actions: UsageActions,
    modifier: Modifier = Modifier,
    sized: Boolean = false,
    tight: Long? = null,
    onClose: () -> Unit = {},
) {
    val waits = plan == null && asked.asking && use?.byPlan == true
    Column(modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Edge, vertical = 18.dp), Arrangement.spacedBy(16.dp)) {
        if (use != null) Context(use, asked.unset, actions, sized, tight)
        if (cache != null) CacheDetail(cache, asked.unkept, actions.cache)
        if (use != null && asked.compacts) {
            val compact = {
                actions.compact()
                onClose()
            }
            Act(text(if (asked.compacting) R.string.compacting else R.string.compact), compact, Modifier.fillMaxWidth(), enabled = !asked.compacting)
        }
        if (use != null && (plan != null || waits)) Hairline()
        if (plan != null) {
            Left(plan, asked, actions.ask)
        } else if (waits) {
            // As high as two limits, which most plans have.
            Box(Modifier.heightIn(min = 150.dp)) { Text(text(R.string.plan_loading), color = Coy.colors.muted, style = Type.body) }
        }
    }
}

@Composable
private fun Context(use: ContextUse, unset: Boolean, actions: UsageActions, sized: Boolean, tight: Long?) {
    val colors = Coy.colors
    var open by remember { mutableStateOf(sized) }
    // A size that the conversation has no room in, until the person says that it shall be.
    var asks by remember { mutableStateOf(tight) }
    val sizes = use.sizes
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
        if (open && sizes.isNotEmpty()) {
            // Above the line that was pressed: the sheet stands on its lower edge and grows upwards, so nothing moves from under the finger.
            Column(Modifier.fillMaxWidth().padding(bottom = 8.dp), Arrangement.spacedBy(6.dp)) {
                Text(text(R.string.context_size), Modifier.semantics { heading() }, style = Type.entry)
                val pick = { size: Long ->
                    asks = null
                    open = false
                    actions.size(size)
                }
                Column(Modifier.outset(10.dp)) {
                    sizes.forEach { size ->
                        SizeLine(size, asks == size.tokens) {
                            when {
                                size.chosen -> open = false
                                size.tight -> asks = size.tokens
                                else -> pick(size.tokens)
                            }
                        }
                    }
                }
                val warned = sizes.find { it.tokens == asks }
                if (warned == null) {
                    Text(text(if (use.byPlan) R.string.context_cost_plan else R.string.context_cost_money), color = colors.muted, style = Type.body.breaking)
                    Text(text(R.string.context_counts), color = colors.muted, style = Type.body.breaking)
                } else {
                    val words = if (use.compacts) R.string.context_summary else R.string.context_past
                    Text(text(words, use.used), color = colors.warning, style = Type.body.breaking)
                    val no = @Composable { place: Modifier -> Act(text(R.string.cancel), { asks = null }, place) }
                    val yes = @Composable { place: Modifier -> Act(text(R.string.context_use, warned.said), { pick(warned.tokens) }, place) }
                    if (largeText) {
                        Column(Modifier.calmAbout(warned), Arrangement.spacedBy(8.dp)) {
                            yes(Modifier.fillMaxWidth())
                            no(Modifier.fillMaxWidth())
                        }
                    } else {
                        Row(Modifier.fillMaxWidth().calmAbout(warned), Arrangement.spacedBy(8.dp, Alignment.End)) {
                            no(Modifier)
                            yes(Modifier)
                        }
                    }
                }
            }
            Hairline()
        }
        val state = text(if (open) R.string.show_less else R.string.show_more)
        val line = @Composable { place: Modifier ->
            Row(place, Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                Text(text(R.string.context_usage), Modifier.weight(1f), style = Type.entry.breaking)
                val used = if (use.estimated) text(R.string.context_about, use.used) else use.used
                Text("$used / ${use.window}", color = colors.muted, style = Type.body)
                if (sizes.isNotEmpty()) Glyph(Icons.Unfold, Modifier.rotate(if (open) 0f else 180f), 17.dp, colors.muted)
            }
        }
        if (sizes.isEmpty()) {
            line(Modifier.fillMaxWidth())
        } else {
            val fold = {
                open = !open
                asks = null
            }
            Pressable(fold, Modifier.fillMaxWidth().semantics { stateDescription = state }, InnerShape, says = text(R.string.context_size)) {
                line(Modifier.fillMaxWidth().heightIn(min = TouchSize))
            }
        }
        Bar(use.percent / 100f, color = if (use.nearlyFull) colors.warning else colors.muted)
        if (use.next != null) Text(text(R.string.context_next, use.next), color = colors.muted, style = Type.body.breaking)
        if (unset) Text(text(R.string.context_unset), color = colors.danger, style = Type.body.breaking)
    }
}

/** Wider than its place by [by] on each side, so that the words within a plate stand where those above it do. */
private fun Modifier.outset(by: Dp) = layout { inner, room ->
    val wide = room.maxWidth + 2 * by.roundToPx()
    val placed = inner.measure(room.copy(minWidth = wide, maxWidth = wide))
    layout(room.maxWidth, placed.height) { placed.place(-by.roundToPx(), 0) }
}

@Composable
private fun SizeLine(size: ContextSize, asked: Boolean, onClick: () -> Unit) {
    val colors = Coy.colors
    Pressable(
        onClick,
        Modifier.fillMaxWidth().semantics {
            role = Role.RadioButton
            selected = size.chosen
        },
        RoundedCornerShape(12.dp),
        if (asked) colors.plate else Color.Transparent,
    ) {
        Row(Modifier.fillMaxWidth().heightIn(min = TouchSize).padding(horizontal = 10.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
            val name = if (size.byDefault) text(R.string.context_default, size.said) else size.said
            Text(name, Modifier.weight(1f), color = if (size.tight) colors.muted else colors.text, style = Type.body)
            if (size.tight) Glyph(Icons.Alert, size = 17.dp, tint = colors.warning)
            if (size.chosen) Glyph(Icons.Check, tint = colors.accent)
        }
    }
}

/** What is left at the provider: of each limit that a message counts for, and in credits or money. */
@Composable
private fun Left(plan: Plan, asked: UsageAsked, onAsk: () -> Unit) {
    val colors = Coy.colors
    val resources = LocalResources.current
    val now = rememberNow(EVERY_MS)
    val age = remember(plan, now, resources) { resources.ageWords(plan, now) }
    val again = @Composable {
        if (asked.asking) {
            Box(Modifier.size(TouchSize), Alignment.Center) { WorkingMark(size = 16.dp, color = colors.muted) }
        } else {
            IconAct(Icons.Again, text(R.string.plan_refresh), onAsk, tint = colors.muted, iconSize = 18.dp)
        }
    }
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(14.dp)) {
        Row(Modifier.fillMaxWidth().heightIn(min = 24.dp), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                val name = if (plan.limits.isEmpty()) resources.amountName(plan.amounts[0]) else text(R.string.plan_limits)
                Text(name, Modifier.semantics { heading() }, style = Type.entry.breaking)
                if (asked.unread) Text(text(R.string.plan_unread), color = colors.warning, style = Type.meta.breaking)
                if (age != null) Text(age, color = colors.muted, style = Type.meta.breaking)
            }
            // One amount alone needs no heading: it stands in that line itself.
            if (plan.limits.isEmpty()) Text(resources.amountWords(plan.amounts[0]), style = Type.body)
            Box(Modifier.offset(x = 14.dp)) { again() }
        }
        plan.limits.forEach { LimitLine(it, now) }
        plan.amounts.drop(if (plan.limits.isEmpty()) 1 else 0).forEach { amount ->
            Row(Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}, Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Text(resources.amountName(amount), Modifier.weight(1f), style = Type.entry.breaking)
                Text(resources.amountWords(amount), style = Type.body)
            }
        }
    }
}

@Composable
private fun LimitLine(limit: PlanLimit, now: Long) {
    val colors = Coy.colors
    val resources = LocalResources.current
    // As the page Usage of the desktop colours what is used.
    val ink =
        if (limit.nearlyUsedUp) {
            colors.danger
        } else if (limit.left <= LITTLE) {
            colors.warning
        } else {
            colors.accent
        }
    Column(Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}, Arrangement.spacedBy(5.dp)) {
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp)) {
            Facts(resources.limitName(limit).map { Fact(it) }, Modifier.weight(1f), style = Type.body)
            // Of a bar for what is left there is nothing to be seen when nothing is.
            Text(resources.leftWords(limit), color = if (limit.nearlyUsedUp) colors.danger else colors.text, style = Type.body)
        }
        Bar(limit.left / 100f, color = ink)
        resources.resetWords(limit, now)?.let { Text(it, color = colors.muted, style = Type.meta.breaking) }
    }
}

/** With so little left, in percent, the bar of a limit warns. */
private const val LITTLE = 30
