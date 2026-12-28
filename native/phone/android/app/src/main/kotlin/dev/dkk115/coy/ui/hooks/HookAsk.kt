package dev.dkk115.coy.ui.hooks

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.HookCard
import dev.dkk115.coy.model.HookFailure
import dev.dkk115.coy.model.folderName
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Card
import dev.dkk115.coy.ui.parts.Choices
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Fact
import dev.dkk115.coy.ui.parts.Facts
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Hairline
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.InnerShape
import dev.dkk115.coy.ui.parts.Pressable
import dev.dkk115.coy.ui.parts.Sheet
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.calmTaps
import dev.dkk115.coy.ui.parts.largeText
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.counted
import dev.dkk115.coy.words.text

// The question whether the hooks of a folder shall run (ADR 0053), over the field for a message and for a new task. Nothing waits for it: one
// writes and sends meanwhile, and whoever has answered at the computer sees it go.

/** [lost]: why an answer did not get to the computer. [answer]: whether they shall run. */
@Immutable
data class HookAsk(val card: HookCard, val lost: HookFailure? = null, val answer: (run: Boolean) -> Unit = {})

/** So many hooks stand on the card before the person has asked for all. */
private const val FIRST = 2

/** The question over a field, and whether the person has the whole of it before them. */
@Stable
internal class HookOverField(val ask: HookAsk?, private val held: MutableState<Boolean>) {
    var whole: Boolean
        get() = held.value && ask != null
        set(value) {
            held.value = value
        }
}

@Composable
internal fun rememberHookOver(ask: HookAsk?): HookOverField {
    val held = rememberSaveable { mutableStateOf(false) }
    // Answered at the computer, it goes. The next one is not to open by itself.
    LaunchedEffect(ask == null) { if (ask == null) held.value = false }
    return HookOverField(ask, held)
}

/** On a phone that lies on its side the card would leave nothing of the field below it, nor of what stands above. */
private val LOW = 480.dp

/** Shows the question, on one [line] where there is no room for the card, and the whole of it over the screen. */
@Composable
internal fun HookOver(over: HookOverField, line: Boolean, modifier: Modifier = Modifier, named: Boolean = false) {
    val ask = over.ask ?: return
    val onWhole = { over.whole = true }
    val low = LocalWindowInfo.current.containerDpSize.height < LOW
    if (line || low) HookAskStrip(ask, onWhole, modifier, named) else HookAskCard(ask, onWhole, modifier, named)
    if (over.whole) HookAskSheet(ask) { over.whole = false }
}

/**
 * The question as a card. It takes at most half of the screen, as a request does, and scrolls where it needs more. [named]: the folder is not to
 * be seen around it, so the card says which one it is.
 */
@Composable
internal fun HookAskCard(ask: HookAsk, onWhole: () -> Unit, modifier: Modifier = Modifier, named: Boolean = false) {
    val rows = ask.card.rows
    val highest = LocalWindowInfo.current.containerDpSize.height * (if (largeText) 0.36f else 0.4f)
    Card(modifier.calmTaps(), padding = 0.dp) {
        Column(
            Modifier
                .weight(1f, fill = false)
                .heightIn(max = highest)
                .verticalScroll(rememberScrollState())
                .padding(start = 14.dp, end = 14.dp, top = 12.dp),
            Arrangement.spacedBy(8.dp),
        ) {
            // A large text leaves room for the hooks or for what one is. The sheet has both.
            About(ask.card, named, what = !largeText)
            Column(Modifier.fillMaxWidth().clip(InnerShape).background(Coy.colors.layer1)) {
                rows.take(FIRST).forEachIndexed { place, row ->
                    if (place > 0) Hairline(Modifier.padding(start = 12.dp))
                    Column(
                        Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}.padding(horizontal = 12.dp, vertical = 8.dp),
                        Arrangement.spacedBy(1.dp),
                    ) {
                        Moment(row, Type.label)
                        Runs(row, words = Type.meta)
                    }
                }
                if (rows.size > FIRST) {
                    Hairline(Modifier.padding(start = 12.dp))
                    More(rows.size - FIRST, onWhole)
                }
            }
        }
        NotMade(ask.card.refused, ask.lost, Modifier.padding(start = 14.dp, end = 14.dp, top = 8.dp))
        Answers(ask, Modifier.padding(10.dp))
    }
}

@Composable
private fun About(card: HookCard, named: Boolean, what: Boolean = true) {
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        val folder = Fact(folderName(card.path), Coy.colors.muted, givesWay = true, weight = Type.body.fontWeight).takeIf { named }
        Facts(listOfNotNull(Fact(text(R.string.hooks_ask)), folder), Modifier.semantics { heading() }, style = Type.entry.breaking, lines = 2)
        if (what) Text(counted(R.plurals.hooks_ask_what, card.rows.size), color = Coy.colors.muted, style = Type.meta.breaking)
    }
}

@Composable
private fun More(count: Int, onWhole: () -> Unit) {
    Pressable(onWhole, Modifier.fillMaxWidth().semantics { role = Role.Button }) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = TouchSize).padding(horizontal = 12.dp),
            Arrangement.spacedBy(8.dp),
            Alignment.CenterVertically,
        ) {
            Text(text(R.string.hooks_more, count), Modifier.weight(1f), style = Type.label)
            Glyph(Icons.Right, size = 16.dp, tint = Coy.colors.muted)
        }
    }
}

/** Neither is offered before the other: whether a stranger's programs shall run is for the person to say. */
@Composable
private fun Answers(ask: HookAsk, modifier: Modifier = Modifier) {
    val ready = !ask.card.isChanging
    Choices(modifier.fillMaxWidth()) {
        Act(text(R.string.hooks_do_not_run), { ask.answer(false) }, enabled = ready)
        Act(text(R.string.hooks_do_run), { ask.answer(true) }, enabled = ready)
    }
}

/** The question on one line, for as long as there is no room for more. It opens the whole of it. */
@Composable
internal fun HookAskStrip(ask: HookAsk, onOpen: () -> Unit, modifier: Modifier = Modifier, named: Boolean = false) {
    val colors = Coy.colors
    Pressable(onOpen, modifier.fillMaxWidth().calmTaps().semantics { role = Role.Button }, InnerShape, colors.plate) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = TouchSize).padding(horizontal = 14.dp).semantics { liveRegion = LiveRegionMode.Polite },
            Arrangement.spacedBy(8.dp),
            Alignment.CenterVertically,
        ) {
            val folder = Fact(folderName(ask.card.path), colors.muted, givesWay = true).takeIf { named }
            Facts(listOfNotNull(Fact(text(R.string.hooks_ask), givesWay = false), folder), Modifier.weight(1f), style = Type.label, lines = 1)
            Glyph(Icons.Unfold, Modifier.rotate(180f), 17.dp, colors.muted)
        }
    }
}

/** All hooks that the answer is about, each with the whole of what it runs. */
@Composable
internal fun HookAskSheet(ask: HookAsk, onClose: () -> Unit) = Sheet(onClose) { HookAskDetail(ask) }

@Composable
internal fun HookAskDetail(ask: HookAsk, modifier: Modifier = Modifier) {
    Column(modifier.fillMaxWidth()) {
        LazyColumn(Modifier.weight(1f, fill = false).fillMaxWidth(), contentPadding = PaddingValues(start = Edge, end = Edge, top = 18.dp, bottom = 12.dp)) {
            item { Box(Modifier.padding(bottom = 6.dp)) { About(ask.card, named = true) } }
            itemsIndexed(ask.card.rows) { place, row ->
                if (place > 0) Hairline()
                WholeHook(row, Modifier.padding(vertical = 10.dp))
            }
        }
        Hairline()
        NotMade(ask.card.refused, ask.lost, Modifier.padding(start = Edge, end = Edge, top = 10.dp))
        Answers(ask, Modifier.padding(start = 14.dp, end = 14.dp, top = 10.dp, bottom = 14.dp))
    }
}
