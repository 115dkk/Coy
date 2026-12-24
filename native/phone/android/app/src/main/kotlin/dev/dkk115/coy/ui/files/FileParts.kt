package dev.dkk115.coy.ui.files

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.FileQuestion
import dev.dkk115.coy.model.Stage
import dev.dkk115.coy.model.Traffic
import dev.dkk115.coy.store.Reply
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.BesideLine
import dev.dkk115.coy.ui.parts.Card
import dev.dkk115.coy.ui.parts.Choices
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.Pressable
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.largeText
import dev.dkk115.coy.ui.parts.withoutDisguise
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.CoreText
import dev.dkk115.coy.words.amount
import dev.dkk115.coy.words.counted
import dev.dkk115.coy.words.questionWords
import dev.dkk115.coy.words.stageWords
import dev.dkk115.coy.words.text

/** How much of something has passed. [part]: from 0 to 1. */
@Composable
internal fun Bar(part: Float, modifier: Modifier = Modifier, color: Color = Coy.colors.accent) {
    val colors = Coy.colors
    Box(
        modifier.fillMaxWidth().height(4.dp).clip(CircleShape).background(colors.plate).semantics {
            progressBarRangeInfo = ProgressBarRangeInfo(part.coerceIn(0f, 1f), 0f..1f)
        },
    ) {
        Box(Modifier.fillMaxHeight().fillMaxWidth(part.coerceIn(0f, 1f)).clip(CircleShape).background(color))
    }
}

internal fun part(held: Long, size: Long?): Float = if (size == null || size <= 0) 0f else (held.toDouble() / size).toFloat()

/** May these files go over mobile data, or come at all? [session]: the title of the one whose agent sends them. */
@Composable
fun FileQuestionCard(question: FileQuestion, session: String?, computer: String?, onReply: (Reply) -> Unit, modifier: Modifier = Modifier) {
    val colors = Coy.colors
    val resources = LocalResources.current
    val words = remember(question, session, computer, resources) { resources.questionWords(question, session, computer) }
    Card(modifier) {
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            BesideLine(Type.entry) { Glyph(if (question.comes) Icons.Download else Icons.Upload, tint = colors.warning) }
            Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
                Text(words.title, style = Type.entry.breaking)
                Text(words.what, style = Type.body, maxLines = 3, overflow = TextOverflow.Ellipsis)
                val from = listOfNotNull(words.why, words.note)
                if (from.isNotEmpty()) Text(from.joinToString("\n"), color = colors.muted, style = Type.body, maxLines = 4, overflow = TextOverflow.Ellipsis)
            }
        }
        Choices(Modifier.fillMaxWidth().padding(top = 12.dp)) {
            Act(text(if (question.comes) R.string.file_no else R.string.cancel), { onReply(Reply.No) })
            if (question.metered) Act(text(if (question.comes) R.string.file_take_wifi else R.string.file_send_wifi), { onReply(Reply.OnWifi) })
            Act(text(if (question.comes) R.string.file_take else R.string.send), { onReply(Reply.Now) }, look = Look.Filled)
        }
    }
}

/** The files of a computer that are on their way, as one quiet line. [computer]: its name, when there are several. */
@Composable
fun TrafficRow(traffic: Traffic, computer: String?, there: Boolean, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val colors = Coy.colors
    val resources = LocalResources.current
    val one = traffic.files.singleOrNull()
    val name = one?.name?.let(::withoutDisguise) ?: counted(R.plurals.files, traffic.files.size)
    val waits = traffic.awaitsWifi == traffic.files.size
    val state =
        if (traffic.stage == Stage.Moving) {
            resources.amount(traffic.held, traffic.size)
        } else {
            resources.stageWords(traffic.stage, traffic.files.all { it.comes }, there, waits)
        }
    Pressable(onClick, modifier.fillMaxWidth().padding(horizontal = 8.dp), RoundedCornerShape(12.dp)) {
        Row(Modifier.fillMaxWidth().heightIn(min = 52.dp).padding(horizontal = 12.dp, vertical = 9.dp), Arrangement.spacedBy(8.dp)) {
            BesideLine(Type.body) { Glyph(if (traffic.files.all { it.comes }) Icons.Download else Icons.Upload, size = 18.dp, tint = colors.muted) }
            Column(Modifier.weight(1f), Arrangement.spacedBy(6.dp)) {
                val under = listOfNotNull(state, computer).joinToString(CoreText.AND)
                if (largeText) {
                    Column {
                        Text(name, style = Type.body, maxLines = 2, overflow = TextOverflow.MiddleEllipsis)
                        Text(under, color = colors.muted, style = Type.meta)
                    }
                } else {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                        // The end of a file's name says what it is.
                        Text(name, Modifier.weight(1f, fill = false), style = Type.body, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
                        Text(under, color = colors.muted, style = Type.meta, maxLines = 1)
                    }
                }
                val moves = traffic.stage == Stage.Moving
                if (moves || traffic.held > 0) Bar(part(traffic.held, traffic.size), color = if (moves) colors.accent else colors.muted)
            }
            BesideLine(Type.body) { Glyph(Icons.Right, size = 18.dp, tint = colors.muted) }
        }
    }
}
