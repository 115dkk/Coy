package dev.dkk115.coy.ui.side

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.SideCell
import dev.dkk115.coy.model.SideState
import dev.dkk115.coy.ui.conversation.BlockView
import dev.dkk115.coy.ui.conversation.CopyAct
import dev.dkk115.coy.ui.conversation.Following
import dev.dkk115.coy.ui.conversation.KeepsEnd
import dev.dkk115.coy.ui.conversation.gapAbove
import dev.dkk115.coy.ui.parts.BesideLine
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.NOT_NOW
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.largeText
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.SideAsked
import dev.dkk115.coy.words.sideSaid
import dev.dkk115.coy.words.text
import dev.dkk115.coy.ui.parts.Column as ReadingColumn

// The questions and the answers. A question is quiet and an answer is what is read, as on the desktop: no bubbles, and smaller than the
// conversation, which this is not to be taken for.

@Composable
internal fun Exchanges(shown: SideShown, following: Following, actions: SideActions) {
    val cells = shown.cells
    KeepsEnd(following, cells.size + 1, cells)
    LazyColumn(
        // The keyboard takes room from below: the end stays in sight then too.
        Modifier.fillMaxSize().onSizeChanged { following.keep() },
        following.list,
        PaddingValues(top = 6.dp, bottom = 4.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        itemsIndexed(cells, key = { _, cell -> cell.key }, contentType = { _, cell -> cell::class }) { at, cell ->
            val place = Modifier.widthIn(max = ReadingColumn).padding(horizontal = Edge)
            when (cell) {
                is SideCell.Question -> Question(cell.words, place.padding(top = if (at == 0) 6.dp else 10.dp))
                is SideCell.Prose -> Answer(cell, place)
                is SideCell.End -> End(cell, shown, actions, place)
            }
        }
        item("end") { Spacer(Modifier.size(1.dp)) }
    }
}

@Composable
private fun Question(words: String, modifier: Modifier) {
    val said = text(R.string.side_asked, words)
    SelectionContainer(modifier) {
        Text(
            words,
            Modifier.fillMaxWidth().semantics {
                heading()
                contentDescription = said
            },
            color = Coy.colors.muted,
            fontWeight = FontWeight.SemiBold,
            style = Type.body.breaking,
        )
    }
}

@Composable
private fun Answer(cell: SideCell.Prose, modifier: Modifier) {
    val gap = if (cell.starts) 4 else gapAbove(cell.block) * 2 / 3
    val answer = text(R.string.typed_answer)
    Column(modifier) {
        // The room above it is where a screen reader hears what begins here.
        Spacer(Modifier.fillMaxWidth().heightIn(min = gap.dp).semantics { if (cell.starts) contentDescription = answer })
        BlockView(cell.block, style = Type.body)
    }
}

/** It has the height of its buttons already while the answer comes, so nothing moves when it has come. */
@Composable
private fun End(cell: SideCell.End, shown: SideShown, actions: SideActions, modifier: Modifier) {
    val colors = Coy.colors
    val exchange = cell.exchange
    val running = exchange.state == SideState.Running
    Column(modifier.fillMaxWidth()) {
        if (exchange.state == SideState.Stopped) Why(Icons.Close, colors.muted, text(R.string.side_stopped), null)
        if (exchange.trouble != null && exchange.state == SideState.Failed) {
            val said = LocalResources.current.sideSaid(exchange.trouble, SideAsked.Answer)
            Why(Icons.Stopped, colors.danger, said.what, said.detail)
        }
        if (running) {
            val works = text(R.string.working)
            Row(Modifier.heightIn(min = TouchSize).semantics { contentDescription = works }, verticalAlignment = Alignment.CenterVertically) {
                // At a computer that is away nobody knows whether it still comes.
                if (shown.there) WorkingMark(size = 16.dp, color = colors.muted)
            }
            return@Column
        }
        // The icons begin where the text does, and not the room around them for the finger.
        val again = @Composable {
            if (exchange.state != SideState.Done) {
                Quiet(Icons.Again, text(R.string.try_again), colors.accent, Modifier.offset(x = (-10).dp), shown.mayAsk) { actions.ask(exchange.question) }
            }
        }
        if (cell.answered) {
            Row(Modifier.offset(x = (-15).dp), verticalAlignment = Alignment.CenterVertically) {
                CopyAct(text(R.string.copy_response)) { exchange.answer.trim() }
                Quiet(Icons.Put, text(R.string.side_put), colors.muted, Modifier.weight(1f, fill = false)) { actions.put(exchange.answer.trim()) }
                if (!largeText) Box(Modifier.offset(x = 10.dp)) { again() }
            }
            if (largeText) again()
        } else {
            again()
        }
    }
}

/** Why there is no more of the answer. [detail]: in the provider's own words. */
@Composable
private fun Why(icon: ImageVector, ink: Color, what: String, detail: String?) {
    val colors = Coy.colors
    Row(Modifier.fillMaxWidth().padding(top = 6.dp), Arrangement.spacedBy(8.dp)) {
        BesideLine(Type.body) { Glyph(icon, size = 17.dp, tint = ink) }
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Text(what, color = if (ink == colors.muted) ink else colors.text, style = Type.body.breaking)
            if (detail != null) SelectionContainer { Text(detail, color = colors.muted, style = Type.meta.breaking) }
        }
    }
}

/** What can be done with an answer, in words beside an icon and without a plate: there is a line of them for each. */
@Composable
private fun Quiet(icon: ImageVector, words: String, ink: Color, modifier: Modifier, enabled: Boolean = true, onClick: () -> Unit) {
    Row(
        modifier
            .clip(RoundedCornerShape(12.dp))
            .clickable(enabled, role = Role.Button, onClick = onClick)
            .alpha(if (enabled) 1f else NOT_NOW)
            .heightIn(min = TouchSize)
            .padding(horizontal = 10.dp),
        Arrangement.spacedBy(6.dp),
        Alignment.CenterVertically,
    ) {
        Glyph(icon, size = 18.dp, tint = ink)
        Text(words, color = ink, style = Type.label)
    }
}
