package dev.dkk115.coy.ui.conversation

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import dev.dkk115.coy.R
import dev.dkk115.coy.markdown.Block
import dev.dkk115.coy.markdown.Highlight
import dev.dkk115.coy.markdown.Ink
import dev.dkk115.coy.markdown.Inked
import dev.dkk115.coy.markdown.Mark
import dev.dkk115.coy.markdown.Side
import dev.dkk115.coy.markdown.Span
import dev.dkk115.coy.markdown.Words
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Tokens
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.counted
import dev.dkk115.coy.words.text

private val CodeShape = RoundedCornerShape(12.dp)

/** One block of a Markdown text, over the whole width that it is given. */
@Composable
fun BlockView(block: Block, modifier: Modifier = Modifier, style: TextStyle = Type.reading) {
    when (block) {
        is Block.Paragraph -> {
            SelectionContainer(modifier) { Prose(block.words, Modifier.fillMaxWidth(), style) }
        }

        is Block.Heading -> {
            val size =
                if (block.level <= 1) {
                    20.sp to 28.sp
                } else if (block.level == 2) {
                    18.sp to 26.sp
                } else {
                    16.sp to 24.sp
                }
            Text(
                styled(block.words),
                modifier.fillMaxWidth().semantics { heading() },
                style = style.copy(fontSize = size.first, lineHeight = size.second, fontWeight = FontWeight.Bold, letterSpacing = (-0.01).em),
            )
        }

        is Block.Code -> {
            CodeBlock(block, modifier)
        }

        is Block.Quote -> {
            Quote(block, modifier, style)
        }

        is Block.Entry -> {
            Entry(block, modifier, style)
        }

        is Block.Table -> {
            Table(block, modifier)
        }

        Block.Rule -> {
            Box(modifier.fillMaxWidth().padding(vertical = 8.dp).height(1.dp).background(Coy.colors.borderMuted))
        }
    }
}

/** The room above a block that follows another one of the same text. */
fun gapAbove(block: Block): Int = when (block) {
    is Block.Heading -> if (block.level <= 2) 24 else 20
    is Block.Entry -> if (block.close) 4 else 10
    else -> 12
}

@Composable
private fun Blocks(blocks: List<Block>, style: TextStyle) {
    Column {
        blocks.forEachIndexed { place, block -> BlockView(block, if (place == 0) Modifier else Modifier.padding(top = (gapAbove(block) * 2 / 3).dp), style) }
    }
}

@Composable
private fun Quote(quote: Block.Quote, modifier: Modifier, style: TextStyle) {
    val ink = Coy.colors.borderStrong
    Box(
        modifier
            .fillMaxWidth()
            .drawBehind { drawRect(ink, Offset(1.dp.toPx(), 0f), Size(2.dp.toPx(), size.height)) }
            .padding(start = 15.dp),
    ) {
        Blocks(quote.blocks, style.copy(color = Coy.colors.muted))
    }
}

@Composable
private fun Entry(entry: Block.Entry, modifier: Modifier, style: TextStyle) {
    val colors = Coy.colors
    val line = with(LocalDensity.current) { style.lineHeight.toDp() }
    val scale = LocalDensity.current.fontScale.coerceIn(1f, 1.6f)
    Row(modifier.fillMaxWidth()) {
        when (val mark = entry.mark) {
            Mark.Bullet -> {
                Box(Modifier.width(20.dp).height(line), Alignment.CenterStart) {
                    Box(Modifier.padding(start = 5.dp).size((5 * scale).dp).background(colors.muted, CircleShape))
                }
            }

            is Mark.Number -> {
                Text(
                    "${mark.number}.",
                    Modifier.width(
                        (
                            if (mark.number > 99) {
                                40
                            } else if (mark.number > 9) {
                                30
                            } else {
                                22
                            }
                        ).dp * scale,
                    ),
                    color = colors.muted,
                    style = style.copy(fontFeatureSettings = "tnum"),
                    softWrap = false,
                )
            }

            is Mark.Task -> {
                Box(Modifier.width(28.dp).height(line), Alignment.CenterStart) {
                    val box = RoundedCornerShape(5.dp)
                    if (mark.done) {
                        Box(Modifier.size(18.dp).background(colors.accentPlate, box), Alignment.Center) {
                            Glyph(Icons.Check, size = 14.dp, tint = colors.accent)
                        }
                    } else {
                        Box(Modifier.size(18.dp).border(1.5.dp, colors.borderStrong, box))
                    }
                }
            }
        }
        Box(Modifier.weight(1f)) { Blocks(entry.blocks, style) }
    }
}

/** More lines than this are folded: whoever scrolls past a long file wants to get past it. */
private const val LINES_SHOWN = 24

/** As many lines are laid out as one text. A block that is being written lays only the last of these out again. */
private const val LINES_TOGETHER = 40

@Composable
private fun CodeBlock(block: Block.Code, modifier: Modifier) {
    val colors = Coy.colors
    val lines = remember(block.code) { block.code.count { it == '\n' } + 1 }
    var whole by rememberSaveable { mutableStateOf(false) }
    val folded = lines > LINES_SHOWN + 6 && !whole
    val code = remember(block.code, folded) { if (folded) block.code.lineSequence().take(LINES_SHOWN).joinToString("\n") else block.code }
    Column(
        modifier
            .fillMaxWidth()
            .clip(
                CodeShape,
            ).background(colors.layer1.copy(alpha = if (colors.dark) 0.72f else 1f))
            .border(1.dp, colors.borderMuted, CodeShape),
    ) {
        Row(Modifier.fillMaxWidth().padding(start = 14.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(block.language, Modifier.weight(1f), color = colors.muted, style = Type.meta)
            CopyAct(text(R.string.copy_code)) { block.code }
        }
        SelectionContainer {
            Column(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(start = 14.dp, end = 14.dp, bottom = 12.dp)) {
                val parts = remember(code) { code.lineSequence().chunked(LINES_TOGETHER) { it.joinToString("\n") }.toList() }
                parts.forEach { part ->
                    Text(remember(part, block.language, colors) { inked(part, block.language, colors) }, style = Type.code, softWrap = false)
                }
            }
        }
        if (folded) {
            Box(Modifier.fillMaxWidth().height(1.dp).background(colors.borderMuted))
            Act(counted(R.plurals.show_lines, lines), { whole = true }, Modifier.fillMaxWidth(), Look.Bare)
        }
    }
}

private fun inked(code: String, language: String, colors: Tokens): AnnotatedString = inked(code, Highlight.of(code, language), colors)

internal fun inked(code: String, inks: List<Inked>, colors: Tokens): AnnotatedString {
    if (inks.isEmpty()) return AnnotatedString(code)
    val styles =
        inks.map { (from, to, ink) ->
            val color =
                when (ink) {
                    Ink.Comment -> colors.syntax.comment
                    Ink.Keyword -> colors.syntax.keyword
                    Ink.String -> colors.syntax.string
                    Ink.Number -> colors.syntax.number
                    Ink.Type -> colors.syntax.type
                    Ink.Function -> colors.syntax.function
                    Ink.Meta -> colors.syntax.meta
                    Ink.Added -> colors.success
                    Ink.Removed -> colors.danger
                }
            AnnotatedString.Range(SpanStyle(color = color), from, to)
        }
    return AnnotatedString(code, styles)
}

@Composable
internal fun styled(words: Words): AnnotatedString {
    val colors = Coy.colors
    return remember(words, colors) {
        AnnotatedString
            .Builder(words.text)
            .apply {
                for ((from, to, style) in words.spans) {
                    when (style) {
                        Span.Style.Strong -> {
                            addStyle(SpanStyle(fontWeight = FontWeight.Bold), from, to)
                        }

                        Span.Style.Emphasis -> {
                            addStyle(SpanStyle(fontStyle = FontStyle.Italic), from, to)
                        }

                        Span.Style.Struck -> {
                            addStyle(SpanStyle(textDecoration = TextDecoration.LineThrough), from, to)
                        }

                        Span.Style.Code -> {
                            addStyle(SpanStyle(fontFamily = Type.mono, fontSize = CODE_SIZE.em), from, to)
                        }

                        is Span.Style.Link -> {
                            addLink(
                                LinkAnnotation.Url(style.url, TextLinkStyles(SpanStyle(color = colors.accent, textDecoration = TextDecoration.Underline))),
                                from,
                                to,
                            )
                        }
                    }
                }
            }.toAnnotatedString()
    }
}

/** The size of code within a text: letters of one width look larger than those around them. */
internal const val CODE_SIZE = 0.9f

/** A paragraph, with a plate behind each piece of code. A text's own background is a box as high as the line, with hard corners. */
@Composable
private fun Prose(words: Words, modifier: Modifier, style: TextStyle) {
    val code = remember(words) { words.spans.filter { it.style == Span.Style.Code } }
    if (code.isEmpty()) return Text(styled(words), modifier, style = style)
    val plate = Coy.colors.plate
    var laid by remember { mutableStateOf<TextLayoutResult?>(null) }
    Text(
        styled(words),
        modifier.drawBehind {
            val text = laid ?: return@drawBehind
            val size = style.fontSize.toPx() * CODE_SIZE
            val beyond = 2.dp.toPx()
            for ((from, to) in code) {
                if (to > text.layoutInput.text.length) continue
                for (line in text.getLineForOffset(from)..text.getLineForOffset(to - 1)) {
                    val start = maxOf(from, text.getLineStart(line))
                    val end = minOf(to, text.getLineEnd(line, visibleEnd = true))
                    if (end <= start) continue
                    val left = text.getHorizontalPosition(start, usePrimaryDirection = true)
                    val right =
                        if (end ==
                            text.getLineEnd(line, visibleEnd = true)
                        ) {
                            text.getLineRight(line)
                        } else {
                            text.getHorizontalPosition(end, usePrimaryDirection = true)
                        }
                    val base = text.getLineBaseline(line)
                    drawRoundRect(
                        plate,
                        Offset(left - beyond, base - size * 1.02f),
                        Size(right - left + 2 * beyond, size * 1.38f),
                        CornerRadius(5.dp.toPx()),
                    )
                }
            }
        },
        style = style,
        onTextLayout = { laid = it },
    )
}

/** A table keeps its columns and scrolls sideways: columns that are squeezed into a phone cannot be read. */
@Composable
private fun Table(table: Block.Table, modifier: Modifier) {
    val colors = Coy.colors
    val columns = table.head.size.coerceAtLeast(1)
    val rows = remember(table) { listOf(table.head) + table.rows }
    BoxWithConstraints(modifier.fillMaxWidth().clip(CodeShape).border(1.dp, colors.borderMuted, CodeShape)) {
        val room = constraints.maxWidth
        Box(Modifier.horizontalScroll(rememberScrollState())) {
            Layout(
                content = {
                    rows.forEachIndexed { row, cells ->
                        repeat(columns) { column ->
                            val side = table.sides.getOrNull(column) ?: Side.Start
                            Text(
                                cells.getOrNull(column)?.let { styled(it) } ?: AnnotatedString(""),
                                Modifier.padding(horizontal = 12.dp, vertical = 8.dp),
                                style = if (row == 0) Type.label else Type.body.copy(fontSize = 14.sp, lineHeight = 20.sp),
                                textAlign =
                                    when (side) {
                                        Side.Start -> TextAlign.Start
                                        Side.Centre -> TextAlign.Center
                                        Side.End -> TextAlign.End
                                    },
                            )
                        }
                    }
                    // The plate of the head and the lines between the rows.
                    repeat(rows.size) { row -> Box(Modifier.background(if (row == 0) colors.plate else colors.borderMuted)) }
                },
            ) { measurables, _ ->
                val cells = measurables.subList(0, rows.size * columns)
                val widest = 240.dp.roundToPx()
                val widths =
                    IntArray(columns) { column ->
                        rows.indices.maxOf { row -> cells[row * columns + column].maxIntrinsicWidth(Constraints.Infinity) }.coerceIn(48.dp.roundToPx(), widest)
                    }
                // A narrow table fills the width, so that it does not look as if something was missing.
                val spare = room - widths.sum()
                if (spare > 0) widths.indices.forEach { widths[it] += spare / columns + if (it < spare % columns) 1 else 0 }
                val placed = cells.mapIndexed { at, cell -> cell.measure(Constraints.fixedWidth(widths[at % columns])) }
                val heights = IntArray(rows.size) { row -> (0 until columns).maxOf { placed[row * columns + it].height } }
                val width = widths.sum()
                val line = 1.dp.roundToPx()
                val plates =
                    measurables.subList(rows.size * columns, measurables.size).mapIndexed { row, plate ->
                        plate.measure(Constraints.fixed(width, if (row == 0) heights[0] else line))
                    }
                layout(width, heights.sum()) {
                    var top = 0
                    for (row in rows.indices) {
                        plates[row].place(0, top)
                        var left = 0
                        repeat(columns) { column ->
                            placed[row * columns + column].placeRelative(left, top)
                            left += widths[column]
                        }
                        top += heights[row]
                    }
                }
            }
        }
    }
}
