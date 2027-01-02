package dev.dkk115.coy.ui.reader

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.markdown.Block
import dev.dkk115.coy.model.LinePiece
import dev.dkk115.coy.model.indexOfLine
import dev.dkk115.coy.ui.conversation.BlockView
import dev.dkk115.coy.ui.conversation.gapAbove
import dev.dkk115.coy.ui.conversation.inked
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.FewChoices
import dev.dkk115.coy.ui.parts.Hairline
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.request.digitsWide
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text
import kotlinx.coroutines.flow.first
import dev.dkk115.coy.ui.parts.Column as ReadingColumn

private fun wide() = Modifier.widthIn(max = ReadingColumn).fillMaxWidth()

/** A text, line by line. Markdown is also what it says, and the person chooses between the two. */
@Composable
internal fun TextView(seen: Seen.Text, line: Int?, state: ReaderState, actions: ReaderActions) {
    Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
        if (seen.blocks != null) {
            FewChoices(
                listOf(text(R.string.reader_read), text(R.string.reader_source)),
                if (state.isSource) 1 else 0,
                wide().padding(horizontal = 12.dp, vertical = 6.dp),
            ) { state.isSource = it == 1 }
            Hairline()
        }
        if (seen.pieces.isEmpty() && seen.rest == Rest.None) {
            Text(text(R.string.reader_empty), wide().padding(horizontal = Edge, vertical = 16.dp), color = Coy.colors.muted, style = Type.body)
        } else if (seen.blocks != null && !state.isSource) {
            Blocks(seen.blocks, seen.rest, state.blocks, actions)
        } else {
            Lines(seen, line, state, actions)
        }
    }
}

/** What is left free below the last line. */
@Composable
private fun around(top: Dp) =
    PaddingValues(top = top, bottom = WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom).asPaddingValues().calculateBottomPadding() + 24.dp)

@Composable
private fun Blocks(blocks: List<Block>, rest: Rest, list: LazyListState, actions: ReaderActions) {
    ReadsOn(list, blocks.size, rest, actions.more)
    LazyColumn(Modifier.fillMaxSize(), list, around(4.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        itemsIndexed(blocks, contentType = { _, block -> block::class }) { at, block ->
            BlockView(block, wide().padding(horizontal = Edge).padding(top = (if (at == 0) 12 else gapAbove(block)).dp))
        }
        rest(rest, actions.moreAgain)
    }
}

@Composable
private fun Lines(seen: Seen.Text, line: Int?, state: ReaderState, actions: ReaderActions) {
    val list = state.lines
    val colors = Coy.colors
    ReadsOn(list, seen.pieces.size, seen.rest, actions.more)
    BoxWithConstraints(Modifier.fillMaxSize()) {
        if (!state.hasArrived && line != null) {
            // Before the list is laid out for the first time, so that it is never seen at another place.
            val above = constraints.maxHeight / 3
            DisposableEffect(Unit) {
                list.requestScrollToItem(seen.pieces.indexOfLine(line), -above)
                state.hasArrived = true
                onDispose {}
            }
        }
        SelectionContainer {
            LazyColumn(Modifier.fillMaxSize(), list, around(8.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                itemsIndexed(seen.pieces, contentType = { _, _ -> "line" }) { _, piece ->
                    val isNamed = piece.number == line
                    Row(wide().background(if (isNamed) colors.accentPlate else colors.sheet).padding(start = 10.dp, end = 14.dp)) {
                        // It is no part of the text: neither copied with it nor read out.
                        DisableSelection {
                            Text(
                                if (piece.starts) piece.number.toString() else "",
                                Modifier.width(digitsWide(seen.digits)).clearAndSetSemantics {},
                                if (isNamed) colors.accent else colors.muted,
                                style = Type.code,
                                textAlign = TextAlign.End,
                                softWrap = false,
                            )
                        }
                        Text(
                            remember(piece, colors) { inked(piece.text, piece.inks, colors) },
                            Modifier.weight(1f).padding(start = 12.dp),
                            style = Type.code,
                        )
                    }
                }
                rest(seen.rest, actions.moreAgain)
            }
        }
    }
}

/** Near the end of the [count] that are there, more of them are asked for. */
@Composable
private fun ReadsOn(list: LazyListState, count: Int, rest: Rest, onMore: () -> Unit) {
    if (rest != Rest.Coming) return
    LaunchedEffect(list, count) {
        snapshotFlow { (list.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: 0) > count - AHEAD }.first { it }
        onMore()
    }
}

/** So many lines before the end: what comes is there before the person is. */
private const val AHEAD = 400

private fun LazyListScope.rest(rest: Rest, onAgain: () -> Unit) {
    if (rest == Rest.None) return
    item("rest") {
        DisableSelection {
            if (rest == Rest.Coming) {
                Box(wide().heightIn(min = TouchSize), Alignment.Center) { WorkingMark(color = Coy.colors.muted) }
            } else {
                Row(wide().padding(start = Edge, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(text(R.string.reader_rest_failed), Modifier.weight(1f), color = Coy.colors.muted, style = Type.body.breaking)
                    Act(text(R.string.try_again), onAgain, look = Look.Bare)
                }
            }
        }
    }
}
