package dev.dkk115.coy.ui.side

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Ask
import dev.dkk115.coy.model.Asks
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.Content
import dev.dkk115.coy.model.Conversation
import dev.dkk115.coy.model.Doing
import dev.dkk115.coy.model.Ending
import dev.dkk115.coy.model.Fate
import dev.dkk115.coy.model.Progress
import dev.dkk115.coy.model.RequestRef
import dev.dkk115.coy.model.Session
import dev.dkk115.coy.ui.conversation.AskStrip
import dev.dkk115.coy.ui.conversation.FOOT
import dev.dkk115.coy.ui.conversation.ProgressLine
import dev.dkk115.coy.ui.conversation.WorkLine
import dev.dkk115.coy.ui.parts.BesideLine
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.LinkLine
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.rememberNow
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.goesOn
import dev.dkk115.coy.words.text

/** What the agent does meanwhile, as far as the side chat tells it. */
@Immutable
data class TaskNow(
    /** What waits for the person there, the oldest first. */
    val asks: List<Ask> = emptyList(),
    val working: Boolean = false,
    val doing: Doing? = null,
    /** The steps, while it is at them. */
    val progress: Progress? = null,
    /** How the last turn ended; null while one runs, and where nobody knows. */
    val ended: Ending? = null,
    /** When the computer goes on by itself after a limit. */
    val goesOnAt: Long? = null,
)

/** The conversation knows most. Before it is there the list of sessions knows whether anybody is at work. */
internal fun taskNow(conversation: Conversation, session: Session?, asks: List<Ask>): TaskNow {
    val about = conversation.about
    val working = about?.let { it.working || it.runs.isNotEmpty() } ?: (session?.working == true)
    return TaskNow(
        asks.filter { it.fate !is Fate.Taken },
        working,
        if (about?.working == true) about.doing else session?.doing.takeIf { about == null },
        about?.progress?.takeIf { about.working },
        if (about == null || working) null else conversation.lastEnding(),
        about?.goesOnAt,
    )
}

private fun Conversation.lastEnding(): Ending? = rows.asReversed().firstNotNullOfOrNull { (it.content as? Content.TurnEnd)?.ending }

/**
 * One line of it. It keeps its height whatever it says, so that nothing below moves when a turn ends. What waits for the person has a plate,
 * and leads there. At a computer that is away nobody knows what goes on: then it says how that stands.
 */
@Composable
internal fun TaskLine(task: TaskNow, computer: Computer?, onRequest: (RequestRef) -> Unit, onProgress: () -> Unit, modifier: Modifier = Modifier) {
    val ask = task.asks.firstOrNull()
    val there = computer?.there == true
    Column(modifier.fillMaxWidth().padding(horizontal = 10.dp), Arrangement.spacedBy(4.dp), Alignment.CenterHorizontally) {
        if (computer != null && !there) Slot { LinkLine(computer, Modifier.padding(horizontal = 10.dp, vertical = 6.dp), lines = 2) }
        when {
            ask != null -> {
                AskStrip(ask, first = text(ask.request.asks.waits)) { onRequest(ask.request.ref) }
            }

            !there -> {}

            task.working && task.progress != null -> {
                ProgressLine(task.progress, there = true, typing = true, onProgress, Modifier.widthIn(max = FOOT), above = false)
            }

            else -> {
                Slot { Standing(task) }
            }
        }
    }
}

/** The agent stands still for it, and the words say for what. */
private val Asks.waits: Int
    get() =
        when (this) {
            is Asks.Leave, is Asks.AtTheComputer -> R.string.waiting_approval
            is Asks.Questions, is Asks.Command -> R.string.waiting_answer
        }

@Composable
private fun Slot(content: @Composable () -> Unit) =
    Box(Modifier.widthIn(max = FOOT).fillMaxWidth().heightIn(min = TouchSize), Alignment.CenterStart) { content() }

@Composable
private fun Standing(task: TaskNow) {
    val colors = Coy.colors
    val resources = LocalResources.current
    when {
        task.working -> WorkLine(task.doing)
        task.goesOnAt != null -> Said(Icons.Clock, colors.muted, resources.goesOn(task.goesOnAt, rememberNow(MINUTE_MS)))
        task.ended == Ending.Done -> Said(Icons.Check, colors.success, text(R.string.note_ended))
        task.ended == Ending.Stopped -> Said(Icons.Stopped, colors.muted, text(R.string.turn_cancelled))
        task.ended == Ending.Failed -> Said(Icons.Stopped, colors.danger, text(R.string.note_failed))
    }
}

private const val MINUTE_MS = 60_000L

@Composable
private fun Said(icon: ImageVector, ink: Color, words: String) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 10.dp).semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
        Arrangement.spacedBy(8.dp),
        Alignment.CenterVertically,
    ) {
        BesideLine(Type.meta) { Glyph(icon, size = 16.dp, tint = ink) }
        Text(words, Modifier.weight(1f), color = Coy.colors.muted, style = Type.meta.breaking)
    }
}
