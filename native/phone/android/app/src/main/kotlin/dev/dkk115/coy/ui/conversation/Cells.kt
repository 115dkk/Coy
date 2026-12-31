package dev.dkk115.coy.ui.conversation

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Agent
import dev.dkk115.coy.model.Cell
import dev.dkk115.coy.model.Content
import dev.dkk115.coy.model.Ending
import dev.dkk115.coy.model.PieceState
import dev.dkk115.coy.model.Row
import dev.dkk115.coy.model.Sender
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.Tone
import dev.dkk115.coy.model.ToolState
import dev.dkk115.coy.model.TurnChanges
import dev.dkk115.coy.store.Inside
import dev.dkk115.coy.store.Outgoing
import dev.dkk115.coy.ui.changes.LineCounts
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.BesideLine
import dev.dkk115.coy.ui.parts.Fact
import dev.dkk115.coy.ui.parts.Facts
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.InnerShape
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.Pressable
import dev.dkk115.coy.ui.parts.Shot
import dev.dkk115.coy.ui.parts.ShotAt
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.facts
import dev.dkk115.coy.ui.parts.largeText
import dev.dkk115.coy.ui.parts.rememberNow
import dev.dkk115.coy.ui.parts.withoutDisguise
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.LocalMotion
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.CoreText
import dev.dkk115.coy.words.clock
import dev.dkk115.coy.words.counted
import dev.dkk115.coy.words.dayAndTime
import dev.dkk115.coy.words.elapsed
import dev.dkk115.coy.words.text

/** The room above a cell, by what stands before it: a turn begins with air, and the parts of an answer belong together. */
fun gapAbove(before: Cell?, cell: Cell): Int = when {
    before == null -> 8
    cell is Cell.Bubble -> if (before is Cell.Bubble) 8 else 28
    cell is Cell.Prose && before is Cell.Prose && !cell.starts -> gapAbove(cell.block)
    cell is Cell.Break || before is Cell.Break -> 24
    cell is Cell.End -> 4
    before is Cell.Bubble -> 18
    cell is Cell.Steps || cell is Cell.Helper -> 6
    before is Cell.Steps || before is Cell.Helper || cell is Cell.Sent -> 10
    else -> 12
}

/** Draws a cell, but for the card of [Cell.Sent]: that is about more than the conversation, and the list draws it itself ([SentCard]). */
@Composable
fun CellView(
    cell: Cell,
    computer: String,
    onStep: (Row) -> Unit,
    onOpen: (SessionRef) -> Unit,
    modifier: Modifier = Modifier,
    ways: WaysBelow? = null,
    onChanges: (String) -> Unit = {},
    acts: @Composable (Cell.Bubble) -> Unit = {},
    branch: @Composable (Cell.End) -> Unit = {},
) {
    when (cell) {
        is Cell.Bubble -> ArrivedBubble(cell, computer, onOpen, modifier, acts)
        is Cell.Prose -> BlockView(cell.block, modifier)
        is Cell.Steps -> Steps(cell, onStep, modifier)
        is Cell.Helper -> Helper(cell, onStep, onOpen, modifier)
        is Cell.End -> End(cell, modifier, ways, onChanges, branch)
        is Cell.Break -> Break(cell.content, modifier)
        is Cell.Notice -> Notice(cell.notice, modifier)
        is Cell.NothingNew -> Text(text(R.string.nothing_new), modifier.fillMaxWidth(), Coy.colors.muted, style = Type.meta)
        is Cell.Line -> Facts(cell.facts.map { Fact(it) }, modifier.fillMaxWidth(), color = Coy.colors.muted, style = Type.meta)
        is Cell.Sent -> Unit
    }
}

/** More of a message than this is folded: the person knows what they wrote. */
private const val BUBBLE_LINES = 12

@Composable
private fun ArrivedBubble(cell: Cell.Bubble, computer: String, onOpen: (SessionRef) -> Unit, modifier: Modifier, acts: @Composable (Cell.Bubble) -> Unit) {
    // A touch shows what can be done with it. A long press marks its words, as everywhere.
    var open by rememberSaveable(cell.key) { mutableStateOf(false) }
    val references = cell.thumbnails
    val pictures = references.filterNotNull().map { ShotAt.There(computer, it) }
    Bubble(
        cell.text,
        cell.attached.filterIndexed { at, _ -> references.getOrNull(at) == null },
        modifier,
        pictures,
        onTouch = { open = !open },
        skills = cell.skills,
        over = cell.from?.let { from -> { SentBy(from, onOpen) } },
        under = if (open) ({ acts(cell) }) else null,
    )
}

/** Who wrote a message that is not the person's own. The name of another conversation opens it. */
@Composable
private fun SentBy(from: Sender, onOpen: (SessionRef) -> Unit) {
    val muted = Coy.colors.muted
    val line: @Composable (ImageVector, List<Fact>, Modifier) -> Unit = { sign, words, modifier ->
        Row(modifier, Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
            Glyph(sign, size = 15.dp, tint = muted)
            Facts(words, color = muted, style = Type.meta, lines = 1)
        }
    }
    when (from) {
        Sender.Automation -> {
            line(Icons.Clock, facts(text(R.string.sent_by_automation)), Modifier)
        }

        is Sender.Session -> {
            val title = from.title?.let { Fact(it, Coy.colors.text, givesWay = true) }
            // Its words end where the bubble ends, and the plate of a press reaches beyond them.
            Pressable({ onOpen(from.ref) }, Modifier.offset(x = 8.dp), InnerShape, says = text(R.string.open_conversation)) {
                line(Icons.Talk, listOfNotNull(title) + facts(text(R.string.another_conversation)), Modifier.padding(horizontal = 8.dp, vertical = 8.dp))
            }
        }
    }
}

private val BUBBLE = RoundedCornerShape(20.dp)

/**
 * What the person wrote, on the right. [pictures]: those that came with it, null for one that is not ready yet. [skills]: those that it called.
 * [over]: who wrote it, when it was somebody else.
 */
@Composable
fun Bubble(
    text: String,
    attached: List<String>,
    modifier: Modifier = Modifier,
    pictures: List<ShotAt?> = emptyList(),
    onTouch: (() -> Unit)? = null,
    skills: List<String> = emptyList(),
    over: (@Composable () -> Unit)? = null,
    under: (@Composable () -> Unit)? = null,
) {
    val colors = Coy.colors
    var whole by rememberSaveable { mutableStateOf(false) }
    var cut by remember { mutableStateOf(false) }
    Column(modifier.fillMaxWidth(), Arrangement.spacedBy(6.dp), Alignment.End) {
        over?.invoke()
        if (pictures.isNotEmpty()) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.End), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                pictures.forEachIndexed { place, at ->
                    val name = text(R.string.photo, "${place + 1}")
                    Shot(at, if (pictures.size == 1) ALONE else AMONG, RoundedCornerShape(16.dp), Modifier.semantics { contentDescription = name }) {
                        WorkingMark(size = 18.dp, color = colors.muted)
                    }
                }
            }
        }
        val named = if (attached.size > NAMED) listOf(counted(R.plurals.files, attached.countOfFiles())) else attached.map(::withoutDisguise)
        named.forEach { name ->
            Row(
                Modifier.background(colors.plate, InnerShape).padding(horizontal = 12.dp, vertical = 7.dp),
                Arrangement.spacedBy(6.dp),
                Alignment.CenterVertically,
            ) {
                Glyph(Icons.File, size = 16.dp, tint = colors.muted)
                // The end of a name says what the file is.
                Text(name, style = Type.meta, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
            }
        }
        if (text.isNotEmpty()) {
            val more = text(R.string.show_more)
            Share(0.86f) {
                val touched = if (onTouch == null) Modifier else Modifier.clickable(onClickLabel = more, onClick = onTouch)
                Column(Modifier.clip(BUBBLE).background(colors.bubble).then(touched).padding(horizontal = 16.dp, vertical = 10.dp)) {
                    SelectionContainer {
                        Text(
                            remember(text, skills, colors) { dressed(text, skills, colors) },
                            style = Type.reading.copy(lineHeight = Type.title.lineHeight),
                            maxLines = if (whole) Int.MAX_VALUE else BUBBLE_LINES,
                            overflow = TextOverflow.Ellipsis,
                            onTextLayout = { cut = it.hasVisualOverflow },
                        )
                    }
                    if (cut || whole) {
                        Act(text(if (whole) R.string.show_less else R.string.show_more), { whole = !whole }, Modifier.align(Alignment.End), Look.Bare)
                    }
                }
            }
        }
        under?.invoke()
    }
}

/** How large a picture is that came by itself, and one of several: three of them stand beside each other on a small phone. */
private val ALONE = 156.dp
private val AMONG = 88.dp

/** Gives its content at most this part of the width, and only as much as it needs. */
@Composable
private fun Share(part: Float, content: @Composable () -> Unit) {
    Layout(content) { measurables, constraints ->
        val placed = measurables.single().measure(Constraints(maxWidth = (constraints.maxWidth * part).toInt()))
        layout(placed.width, placed.height) { placed.place(0, 0) }
    }
}

/** More files than this are counted and not named. */
private const val NAMED = 4

/** An entry `+3` stands for those that the message did not name ([namedIn][dev.dkk115.coy.store.namedIn]). */
private fun List<String>.countOfFiles() = sumOf { name -> name.takeIf { it.startsWith('+') }?.drop(1)?.toIntOrNull() ?: 1 }

/** A message that the conversation does not show by itself yet. */
@Composable
fun OutgoingBubble(
    one: Outgoing,
    onAgain: () -> Unit,
    onBack: () -> Unit,
    onWithoutFiles: () -> Unit,
    onFiles: () -> Unit,
    /** How the files of the message stand, in their order. */
    files: List<PieceState>,
    modifier: Modifier = Modifier,
) {
    val colors = Coy.colors
    val (inside, others) = one.files.partition { it.inside != null }
    // Those that cannot go were shown at the field, and the message has gone without them.
    val pictures = inside.mapNotNull { it.inside }.filter { it.state == Inside.State.Ready || it.state == Inside.State.Preparing }
    val shown = pictures.map { picture -> ShotAt.Here(picture.path).takeIf { picture.state == Inside.State.Ready } }
    Bubble(one.text, others.map { it.name.ifEmpty { text(R.string.file) } }, modifier, shown) {
        if (one.awaitsFiles && others.any { !it.landed }) {
            val lost = files.any { it is PieceState.Lost }
            Pressable(onFiles, Modifier, RoundedCornerShape(8.dp), says = text(R.string.files_title)) {
                Row(Modifier.padding(4.dp), Arrangement.spacedBy(5.dp)) {
                    BesideLine(Type.meta) { Glyph(if (lost) Icons.Alert else Icons.Clock, size = 15.dp, tint = if (lost) colors.warning else colors.muted) }
                    Text(
                        text(if (lost) R.string.message_file_lost else R.string.message_awaits_files),
                        color = if (lost) colors.warning else colors.muted,
                        style = Type.meta,
                    )
                }
            }
            FlowRow(Modifier.offset(x = 16.dp), Arrangement.End) {
                Act(text(R.string.back_to_field), onBack, look = Look.Bare)
                if (lost) Act(text(R.string.message_without_files), onWithoutFiles, look = Look.Bare)
            }
            return@Bubble
        }
        val refused = one.refusedFile?.name?.takeIf { one.state == Outgoing.State.Refused }?.let(::withoutDisguise)
        val said =
            when (one.state) {
                Outgoing.State.Waiting if pictures.any { it.state == Inside.State.Preparing } -> R.string.preparing
                Outgoing.State.Waiting -> if (one.task) R.string.starts_later else R.string.sends_later
                Outgoing.State.Going -> if (one.task) R.string.starting else R.string.sending
                Outgoing.State.Arrived -> null
                Outgoing.State.Refused -> if (one.task) R.string.start_refused else R.string.send_refused
                Outgoing.State.Unsure -> if (one.task) R.string.start_unsure else R.string.send_unsure
            } ?: return@Bubble
        Row(Modifier.semantics(mergeDescendants = true) {}, Arrangement.spacedBy(5.dp)) {
            BesideLine(Type.meta) {
                when {
                    one.stuck -> Glyph(Icons.Alert, size = 15.dp, tint = colors.warning)
                    one.state == Outgoing.State.Waiting -> Glyph(Icons.Clock, size = 15.dp, tint = colors.muted)
                    else -> WorkingMark(size = 12.dp, color = colors.muted)
                }
            }
            val words = if (refused == null) text(said) else text(if (one.task) R.string.start_refused_file else R.string.send_refused_file, refused)
            Text(words, color = if (one.stuck) colors.warning else colors.muted, style = Type.meta)
        }
        if (one.stuck || one.state == Outgoing.State.Waiting) {
            FlowRow(Modifier.offset(x = 16.dp), Arrangement.End) {
                Act(text(R.string.back_to_field), onBack, look = Look.Bare)
                if (one.stuck) Act(text(if (one.task) R.string.start_again else R.string.send_again), onAgain, look = Look.Bare)
            }
        }
    }
}

/** What the agent did, as one line: a tap opens the steps, and each step opens what came of it. */
@Composable
private fun Steps(cell: Cell.Steps, onStep: (Row) -> Unit, modifier: Modifier) {
    val single = cell.rows.singleOrNull()
    if (single != null) return Step(single, { onStep(single) }, modifier)
    var open by rememberSaveable { mutableStateOf(false) }
    val colors = Coy.colors
    val state = text(if (open) R.string.show_less else R.string.show_more)
    val name = if (cell.tools > 0) counted(R.plurals.steps, cell.tools) else text(R.string.thought)
    val troubled = !cell.running && cell.rows.any { (it.content as? Content.Tool)?.state == ToolState.Failed }
    Column(modifier.fillMaxWidth()) {
        StepLine(
            icon = if (cell.tools > 0) Icons.Terminal else Icons.Thought,
            what = listOf(name),
            about = emptyList(),
            mono = false,
            // The step below it shows that it runs, or the line above the field: marks that turn everywhere say nothing.
            running = cell.running && open,
            onClick = { open = !open },
            Modifier.semantics { stateDescription = state },
            end = {
                if (troubled) Glyph(Icons.Alert, size = 15.dp, tint = colors.warning)
                Glyph(Icons.Unfold, Modifier.rotate(if (open) 180f else 0f), 17.dp, colors.muted)
            },
        )
        val running = cell.rows.lastOrNull { (it.content as? Content.Tool)?.state == ToolState.Running || (it.content as? Content.Thought)?.running == true }
        // While the steps are closed the one that runs now is what the person wants to know.
        if (!open && running != null) Guided { Step(running, { onStep(running) }) }
        val steps = @Composable { Guided { cell.rows.forEach { row -> Step(row, { onStep(row) }) } } }
        if (LocalMotion.current) {
            AnimatedVisibility(
                open,
                enter = fadeIn() + expandVertically(expandFrom = Alignment.Top),
                exit =
                    fadeOut() + shrinkVertically(shrinkTowards = Alignment.Top),
            ) { steps() }
        } else if (open) {
            steps()
        }
    }
}

/** The lines within belong to the one above. */
@Composable
private fun Guided(content: @Composable () -> Unit) {
    val ink = Coy.colors.borderMuted
    Column(
        Modifier.fillMaxWidth().drawBehind { drawRect(ink, Offset(8.dp.toPx(), 0f), Size(1.dp.toPx(), size.height)) }.padding(start = 22.dp),
    ) { content() }
}

@Composable
private fun Step(row: Row, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val resources = LocalResources.current
    val core = remember(resources) { CoreText(resources) }
    val colors = Coy.colors
    when (val content = row.content) {
        is Content.Thought -> {
            StepLine(
                Icons.Thought,
                listOf(text(if (content.running) R.string.work_thinking else R.string.thought)),
                listOfNotNull(content.line.takeIf { !content.running }),
                mono = false,
                running = content.running,
                onClick,
                modifier,
            )
        }

        is Content.Tool -> {
            val words = remember(content, core) { Triple(core.header(content), core.summary(content), core.outcome(content)) }
            StepLine(
                content.icon,
                words.first,
                words.second,
                mono = !content.prose,
                running = content.state == ToolState.Running,
                onClick,
                modifier,
                note =
                    when {
                        content.blocked != null -> {
                            text(R.string.blocked) to colors.warning
                        }

                        content.state == ToolState.Failed -> {
                            text(R.string.failed) to colors.danger
                        }

                        content.state == ToolState.Warned -> {
                            words.third.firstOrNull()?.let { it to colors.warning }
                        }

                        content.state == ToolState.Running && content.runningSince != null -> {
                            resources.elapsed(rememberNow() - content.runningSince) to colors.muted
                        }

                        else -> {
                            null
                        }
                    },
            )
        }

        else -> {}
    }
}

internal val Content.Tool.icon: ImageVector
    get() {
        val name = CoreText.plain(name)
        return when {
            CoreText.isShell(name) || name == "powershell" -> Icons.Terminal
            name in setOf("read", "list", "ls", "view_image") -> Icons.File
            name in setOf("edit", "write", "apply_patch", "multi_edit", "notebook_edit") -> Icons.Pencil
            name.startsWith("web") || name == "fetch" || name.startsWith("browser") -> Icons.Globe
            name in setOf("agent", "bridge") -> Icons.Agent
            this.name.startsWith("mcp__") -> Icons.Plug
            else -> Icons.Terminal
        }
    }

@Composable
private fun StepLine(
    icon: ImageVector,
    /** What was done, and to what where the words for the work do not say that. */
    what: List<String>,
    /** The facts of what it was about. */
    about: List<String>,
    mono: Boolean,
    running: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    /** How it stands, in a word or two. */
    note: Pair<String, Color>? = null,
    end: (@Composable () -> Unit)? = null,
) {
    val colors = Coy.colors
    val large = largeText
    Pressable(onClick, modifier.fillMaxWidth(), shape = InnerShape, says = text(R.string.details)) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 40.dp).padding(vertical = 6.dp),
            Arrangement.spacedBy(8.dp),
            if (large) Alignment.Top else Alignment.CenterVertically,
        ) {
            BesideLine(Type.body, Modifier.widthIn(min = 18.dp)) {
                if (running) WorkingMark(size = 15.dp, color = colors.muted) else Glyph(icon, size = 17.dp, tint = colors.muted)
            }
            val first = what.mapIndexed { at, words -> if (at == 0) Fact(words) else Fact(words, colors.text, givesWay = true) }
            // What it did keeps its place, and what it was about gives way.
            val second =
                @Composable { place: Modifier ->
                    Facts(
                        about.map { Fact(it) },
                        place,
                        color = colors.muted.copy(alpha = 0.86f),
                        style = if (mono) Type.code else Type.body,
                        lines = 1,
                    )
                }
            val noted = @Composable { if (note != null) Text(note.first, color = note.second, style = Type.meta, maxLines = if (large) 2 else 1) }
            if (large) {
                Column(Modifier.weight(1f, fill = false)) {
                    Facts(first, color = colors.muted, style = Type.body)
                    if (about.isNotEmpty()) second(Modifier)
                    noted()
                }
            } else {
                Facts(first, color = colors.muted, style = Type.body, lines = 1)
                if (about.isNotEmpty()) second(Modifier.weight(1f, fill = false))
                noted()
            }
            if (end != null) BesideLine(Type.body) { Row(verticalAlignment = Alignment.CenterVertically) { end() } }
        }
    }
}

/** Work that another agent does. Its session can be opened, so it is a card and no line. */
@Composable
private fun Helper(cell: Cell.Helper, onStep: (Row) -> Unit, onOpen: (SessionRef) -> Unit, modifier: Modifier) {
    val resources = LocalResources.current
    val core = remember(resources) { CoreText(resources) }
    val colors = Coy.colors
    val tool = cell.tool
    val agent: Agent = cell.agent
    val ended = remember(tool, core) { core.outcome(tool).ifEmpty { core.about(tool) } }
    Pressable(
        { agent.session?.let(onOpen) ?: onStep(cell.row) },
        modifier.fillMaxWidth(),
        shape = RoundedCornerShape(14.dp),
        plate = colors.plate.copy(alpha = colors.plate.alpha * 0.7f),
        says = text(if (agent.session != null) R.string.open_conversation else R.string.details),
    ) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 10.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
            if (tool.state == ToolState.Running) WorkingMark(size = 17.dp, color = colors.muted) else Glyph(Icons.Agent, tint = colors.muted)
            Column(Modifier.weight(1f), Arrangement.spacedBy(1.dp)) {
                // One that the core does not know has no name, and only what this piece of work is called.
                val names = facts(agent.name, agent.tag).mapIndexed { at, it -> if (at == 0) it else it.copy(ink = colors.muted, givesWay = true) }
                Facts(names, style = Type.label, lines = 1)
                val state =
                    when {
                        tool.state == ToolState.Running && tool.runningSince != null -> {
                            facts(text(R.string.working), resources.elapsed(rememberNow() - tool.runningSince))
                        }

                        tool.state == ToolState.Running -> {
                            facts(text(R.string.working))
                        }

                        else -> {
                            ended.map { Fact(it) }
                        }
                    }
                Facts(
                    state,
                    color =
                        if (tool.state ==
                            ToolState.Failed
                        ) {
                            colors.danger
                        } else {
                            colors.muted
                        },
                    style = Type.meta,
                    lines = 1,
                )
            }
            Glyph(Icons.Right, size = 18.dp, tint = colors.muted)
        }
    }
}

/** The ways on below the end of a turn. [timed]: when the limit starts anew is told there or over the field, and not once more. */
@Immutable
class WaysBelow(val timed: Boolean, val content: @Composable () -> Unit)

/** The end of a turn: how long it worked and when it was done, and the whole answer to be copied or gone on from. */
@Composable
private fun End(cell: Cell.End, modifier: Modifier, ways: WaysBelow?, onChanges: (String) -> Unit, branch: @Composable (Cell.End) -> Unit) {
    val resources = LocalResources.current
    val colors = Coy.colors
    val end = cell.end
    val time = resources.elapsed(end.workedMs)
    val words =
        when (end.ending) {
            Ending.Done -> {
                if (!cell.worked) {
                    null
                } else if (time.isEmpty()) {
                    text(R.string.turn_complete)
                } else {
                    text(R.string.turn_worked, time)
                }
            }

            Ending.Stopped -> {
                if (time.isEmpty()) text(R.string.turn_cancelled) else text(R.string.turn_cancelled_after, time)
            }

            Ending.Failed -> {
                null
            }
        }
    Column(modifier.fillMaxWidth()) {
        end.failure?.let { failure ->
            val core = remember(resources) { CoreText(resources) }
            val until = failure.limit?.until?.takeIf { ways?.timed != true }
            val now = if (until == null) 0 else rememberNow(MINUTES_MS)
            val resets = until?.takeIf { it > now }?.let { resources.dayAndTime(it, now) }
            val (what, how) = remember(failure, core, resets) { core.failure(failure, resets) }
            val plate = Modifier.padding(top = 8.dp).background(colors.plate, RoundedCornerShape(14.dp))
            Column(
                modifier =
                    Modifier.fillMaxWidth().then(plate).padding(
                        start = 14.dp,
                        end = 14.dp,
                        top = 12.dp,
                        bottom =
                            if (failure.details == null || ways != null) {
                                12.dp
                            } else {
                                4.dp
                            },
                    ),
            ) {
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    BesideLine(Type.entry) { Glyph(Icons.Stopped, size = 19.dp, tint = colors.danger) }
                    Column(Modifier.weight(1f)) {
                        Text(what, style = Type.entry.breaking)
                        how?.let { Text(it, style = Type.body.breaking) }
                        failure.details?.let { Raw(it) }
                    }
                }
                // As wide as the card: the words of two of them have room there beside each other, or under each other.
                if (ways != null) Box(Modifier.padding(top = if (failure.details == null) 12.dp else 4.dp)) { ways.content() }
            }
        }
        end.changes?.takeIf { it.files.isNotEmpty() }?.let { Changed(it, onChanges) }
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            val at = cell.at?.let { resources.clock(it) }
            Facts(
                facts(words, at),
                Modifier.weight(1f).padding(vertical = 6.dp),
                color = colors.muted,
                style = Type.meta,
            )
            // The last icon ends where the text does, and not the room around it for the finger.
            Row(Modifier.offset(x = 14.dp)) {
                if (cell.branches) branch(cell)
                if (cell.reply.isNotEmpty()) CopyAct(text(R.string.copy_response)) { cell.reply }
            }
        }
    }
}

/** How much the turn changed in files. It leads to them where the computer still has what they were. */
@Composable
private fun Changed(changes: TurnChanges, onOpen: (String) -> Unit) {
    val colors = Coy.colors
    val row = @Composable {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(start = 14.dp, end = 10.dp, top = 8.dp, bottom = 8.dp),
            Arrangement.spacedBy(10.dp),
            Alignment.CenterVertically,
        ) {
            Glyph(Icons.Changes, size = 19.dp, tint = colors.muted)
            Column(Modifier.weight(1f)) {
                Text(counted(R.plurals.changed_files, changes.files.size), style = Type.label)
                if (changes.files.all { it.undone }) Text(text(R.string.undone), color = colors.muted, style = Type.meta)
            }
            LineCounts(changes.files.sumOf { it.added }, changes.files.sumOf { it.removed })
            if (changes.checkpoint != null) Glyph(Icons.Right, size = 18.dp, tint = colors.muted)
        }
    }
    val place = Modifier.padding(top = 8.dp).fillMaxWidth()
    val shape = RoundedCornerShape(14.dp)
    if (changes.checkpoint == null) {
        Box(place.background(colors.plate, shape).semantics(mergeDescendants = true) {}) { row() }
    } else {
        Pressable({ onOpen(changes.checkpoint) }, place, shape, colors.plate) { row() }
    }
}

/** What a provider said in its own words, for whoever wants to know. */
@Composable
private fun Raw(details: String) {
    var open by rememberSaveable { mutableStateOf(false) }
    if (open) {
        SelectionContainer { Text(details, Modifier.padding(top = 6.dp), color = Coy.colors.muted, style = Type.code) }
    } else {
        Act(text(R.string.details), { open = true }, Modifier.offset(x = (-16).dp), Look.Bare)
    }
}

@Composable
private fun Break(content: Content, modifier: Modifier) {
    val colors = Coy.colors
    val words =
        when (content) {
            is Content.Compacted -> {
                when {
                    content.running -> text(R.string.compacting)
                    content.failed -> text(R.string.failed)
                    content.before != null && content.after != null -> text(R.string.compacted_sizes, content.before, content.after)
                    else -> text(R.string.compacted)
                }
            }

            Content.Cleared -> {
                text(R.string.context_cleared)
            }

            is Content.ModelChanged -> {
                text(R.string.switched_to, content.model)
            }

            Content.Forked -> {
                text(R.string.conversation_forked)
            }

            else -> {
                return
            }
        }
    Row(modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Box(Modifier.weight(1f).height(1.dp).background(colors.borderMuted))
        Text(words, Modifier.widthIn(max = 260.dp), color = colors.muted, style = Type.meta, textAlign = TextAlign.Center)
        Box(Modifier.weight(1f).height(1.dp).background(colors.borderMuted))
    }
}

@Composable
private fun Notice(notice: Content.Notice, modifier: Modifier) {
    val resources = LocalResources.current
    val colors = Coy.colors
    val words = remember(notice, resources) { CoreText(resources).notice(notice) }
    val (icon, ink) =
        when (notice.tone) {
            Tone.Error -> Icons.Stopped to colors.danger
            Tone.Warning -> Icons.Alert to colors.warning
            Tone.Info -> Icons.Thought to colors.muted
        }
    Row(modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
        BesideLine(Type.body) { Glyph(icon, size = 17.dp, tint = ink) }
        Text(words, color = if (notice.tone == Tone.Info) colors.muted else colors.text, style = Type.body)
    }
}
