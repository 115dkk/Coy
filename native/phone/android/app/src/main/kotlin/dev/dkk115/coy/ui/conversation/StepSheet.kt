package dev.dkk115.coy.ui.conversation

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.markdown.MarkdownText
import dev.dkk115.coy.model.Content
import dev.dkk115.coy.model.Row
import dev.dkk115.coy.model.ToolState
import dev.dkk115.coy.ui.parts.BesideLine
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Fact
import dev.dkk115.coy.ui.parts.Facts
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.InnerShape
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.largeText
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.CoreText
import dev.dkk115.coy.words.text

/** What a step was about and what came of it, in full. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun StepSheet(row: Row, onClose: () -> Unit) {
    ModalBottomSheet(
        onDismissRequest = onClose,
        sheetState = rememberBottomSheetState(SheetValue.Hidden),
        containerColor = if (Coy.colors.dark) Coy.colors.band else Coy.colors.base,
        scrimColor = Coy.colors.scrim,
        dragHandle = { BottomSheetDefaults.DragHandle(color = Coy.colors.borderStrong) },
    ) { StepDetail(row) }
}

@Composable
fun StepDetail(row: Row, modifier: Modifier = Modifier) {
    val colors = Coy.colors
    val resources = LocalResources.current
    val core = remember(resources) { CoreText(resources) }
    when (val content = row.content) {
        is Content.Thought -> {
            val blocks = remember(content.text) { MarkdownText(files = true).read(content.text.ifBlank { content.line.orEmpty() }) }
            LazyColumn(modifier.fillMaxWidth().padding(horizontal = Edge)) {
                item { Head(content.running, Icons.Thought, listOf(text(if (content.running) R.string.work_thinking else R.string.thought)), emptyList()) }
                items(blocks) {
                    BlockView(it, Modifier.padding(top = gapAbove(it).dp), Type.body.copy(color = colors.muted, lineHeight = Type.title.lineHeight))
                }
                item { Row(Modifier.padding(bottom = 24.dp)) {} }
            }
        }

        is Content.Tool -> {
            val outcome = remember(content, core) { core.outcome(content) }
            LazyColumn(modifier.fillMaxWidth().padding(horizontal = Edge)) {
                item {
                    Head(content.state == ToolState.Running, content.icon, core.header(content), outcome.takeIf { content.state != ToolState.Failed }.orEmpty())
                }
                val about = core.about(content)
                if (about.isNotEmpty()) {
                    item { Piece(content.summary, Modifier.padding(top = 12.dp), about) }
                }
                content.blocked?.let { blocked ->
                    item {
                        Column(
                            Modifier.fillMaxWidth().padding(top = 12.dp).clip(InnerShape).background(colors.warningPlate).padding(12.dp),
                            Arrangement.spacedBy(3.dp),
                        ) {
                            Text(text(R.string.auto_mode_blocked), style = Type.button)
                            listOfNotNull(blocked.rule, blocked.reason).forEach { Text(it, style = Type.body) }
                        }
                    }
                }
                if (content.state == ToolState.Failed && outcome.isNotEmpty()) {
                    item { Facts(outcome.map { Fact(it) }, Modifier.padding(top = 12.dp), color = colors.danger, style = Type.body) }
                }
                content.body?.let { body -> item { Piece(body, Modifier.padding(top = 10.dp)) } }
                item { Row(Modifier.padding(bottom = 24.dp)) {} }
            }
        }

        else -> {}
    }
}

@Composable
private fun Head(running: Boolean, icon: ImageVector, what: List<String>, outcome: List<String>) {
    val colors = Coy.colors
    val large = largeText
    val ended = @Composable { lines: Int -> Facts(outcome.map { Fact(it) }, color = colors.muted, style = Type.meta, lines = lines) }
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp)) {
        BesideLine(Type.title) { if (running) WorkingMark(size = 18.dp) else Glyph(icon, tint = colors.muted) }
        Column(Modifier.weight(1f)) {
            Facts(what.map { Fact(it) }, Modifier.semantics { heading() }, style = Type.title, lines = 2)
            if (large) ended(Int.MAX_VALUE)
        }
        if (!large) BesideLine(Type.title) { ended(1) }
    }
}

/** The most that is laid out of a result. What is longer is read on the computer. */
private const val LONGEST = 24_000

/**
 * Lines are wrapped: a result is read with one hand, and one that runs out of the screen looks as if it ended there. [facts]: what the text
 * says, where that is several things. It is copied as it was written.
 */
@Composable
internal fun Piece(text: String, modifier: Modifier = Modifier, facts: List<String> = listOf(text)) {
    val shown = remember(facts) { facts.map { fact -> Fact(fact.trimEnd().let { if (it.length > LONGEST) it.take(LONGEST) + "\n…" else it }) } }
    Box(modifier.fillMaxWidth().clip(InnerShape).background(Coy.colors.layer1)) {
        SelectionContainer { Facts(shown, Modifier.fillMaxWidth().padding(start = 12.dp, top = 13.dp, bottom = 13.dp, end = 44.dp), style = Type.code) }
        CopyAct(text(R.string.copy), Modifier.align(Alignment.TopEnd)) { text }
    }
}
