package dev.dkk115.coy.ui.task

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.StartContext
import dev.dkk115.coy.model.StartPart
import dev.dkk115.coy.model.folderName
import dev.dkk115.coy.ui.files.Bar
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Pressable
import dev.dkk115.coy.ui.parts.SmallChip
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.withText
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text

/** So many files or servers have a line. */
private const val LINES = 4

/** How much goes with every message of a new task, as a number beside what it starts with. It leads to what it is made of. */
@Composable
internal fun StartChip(start: StartContext, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val colors = Coy.colors
    val ink = if (start.aLot) colors.warning else colors.muted
    val track = colors.borderStrong
    val ring = @Composable {
        Canvas(Modifier.size(15.dp.withText())) {
            val wide = size.minDimension * 0.17f
            val at = Offset(wide / 2, wide / 2)
            val round = Size(size.width - wide, size.height - wide)
            drawArc(track, 0f, 360f, useCenter = false, at, round, style = Stroke(wide))
            val full = 3.6f * (start.percent ?: 0)
            if (full > 0) drawArc(ink, -90f, full, useCenter = false, at, round, style = Stroke(wide, cap = StrokeCap.Round))
        }
    }
    SmallChip(start.tokens, text(R.string.start_context), modifier, ring, onClick, choice = false)
}

/** The parts with their sizes. One that the settings of the computer change leads there: [onPage]. */
@Composable
internal fun StartDetail(start: StartContext, onPage: (String) -> Unit, modifier: Modifier = Modifier) {
    val colors = Coy.colors
    Column(modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(vertical = 18.dp), Arrangement.spacedBy(10.dp)) {
        Column(Modifier.fillMaxWidth().padding(horizontal = Edge), Arrangement.spacedBy(8.dp)) {
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Text(text(R.string.start_context), Modifier.weight(1f).semantics { heading() }, style = Type.entry.breaking)
                Text(listOfNotNull(start.tokens, start.window).joinToString(" / "), color = colors.muted, style = Type.body)
            }
            if (start.percent != null) Bar(start.percent / 100f, color = if (start.aLot) colors.warning else colors.muted)
        }
        Column(Modifier.fillMaxWidth()) { start.parts.forEach { Part(it, onPage) } }
        Column(Modifier.fillMaxWidth().padding(horizontal = Edge), Arrangement.spacedBy(8.dp)) {
            if (start.waiting.isNotEmpty()) {
                Text(text(R.string.start_waiting, start.waiting.joinToString()), color = colors.muted, style = Type.body.breaking)
            }
            Text(text(R.string.start_about), color = colors.muted, style = Type.body.breaking)
        }
    }
}

@Composable
private fun Part(part: StartPart, onPage: (String) -> Unit) {
    val colors = Coy.colors
    val page = part.page
    val line = @Composable {
        Row(
            Modifier.fillMaxWidth().heightIn(min = TouchSize).padding(horizontal = Edge),
            Arrangement.spacedBy(10.dp),
            Alignment.CenterVertically,
        ) {
            Text(text(part.kind.words()), Modifier.weight(1f), style = Type.body.breaking)
            Text(part.tokens, color = colors.muted, style = Type.body)
            // The sizes stand under each other, with the arrow and without.
            Box(Modifier.size(16.dp.withText())) { if (page != null) Glyph(Icons.Right, size = 16.dp, tint = colors.muted) }
        }
    }
    Column(Modifier.fillMaxWidth()) {
        if (page != null) {
            Pressable({ onPage(page) }, Modifier.fillMaxWidth(), says = text(R.string.settings)) { line() }
        } else {
            Box(Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}) { line() }
        }
        part.items.take(LINES).forEach { item ->
            Row(
                Modifier.fillMaxWidth().padding(start = Edge + 14.dp, end = Edge, bottom = 6.dp).semantics(mergeDescendants = true) {},
                Arrangement.spacedBy(10.dp),
            ) {
                val isFile = part.kind == StartPart.Kind.Files
                Column(Modifier.weight(1f)) {
                    Text(if (isFile) folderName(item.name) else item.name, color = colors.text, style = Type.meta.breaking)
                    if (isFile) Text(item.name, color = colors.muted, style = Type.meta.breaking)
                }
                Text(item.tokens, color = colors.muted, style = Type.meta)
                Box(Modifier.size(16.dp.withText()))
            }
        }
        if (part.items.size > LINES) {
            val more = text(R.string.start_more, part.items.size - LINES)
            Text(more, Modifier.padding(start = Edge + 14.dp, end = Edge, bottom = 6.dp), color = colors.muted, style = Type.meta)
        }
    }
}

private fun StartPart.Kind.words(): Int = when (this) {
    StartPart.Kind.Base -> R.string.start_base
    StartPart.Kind.Model -> R.string.start_model
    StartPart.Kind.Files -> R.string.start_files
    StartPart.Kind.Project -> R.string.start_project
    StartPart.Kind.Agents -> R.string.agents
    StartPart.Kind.Skills -> R.string.start_skills
    StartPart.Kind.Memory -> R.string.start_memory
    StartPart.Kind.Tools -> R.string.start_tools
    StartPart.Kind.Mcp -> R.string.start_mcp
}
