package dev.dkk115.coy.ui.conversation

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.text
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.AgentProgress
import dev.dkk115.coy.model.HowFar
import dev.dkk115.coy.model.Progress
import dev.dkk115.coy.model.Step
import dev.dkk115.coy.model.StepGroup
import dev.dkk115.coy.model.held
import dev.dkk115.coy.ui.parts.BesideLine
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Fact
import dev.dkk115.coy.ui.parts.FactsAndText
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Hairline
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.InnerShape
import dev.dkk115.coy.ui.parts.Pressable
import dev.dkk115.coy.ui.parts.StepRing
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.largeText
import dev.dkk115.coy.ui.parts.withText
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.listed
import dev.dkk115.coy.words.text

// How far the work is (docs/adr/0036): one line over the field, and the list that it opens. The desktop has the same in `steps_strip.rs`.

/** `2/7`. A screen reader is given words for it. */
@Composable
internal fun HowFar.figure(ink: Color = Color.Unspecified) =
    Fact("$done/$of", ink, givesWay = false, weight = FontWeight.SemiBold, heard = text(R.string.todo_done_of, done, of))

/**
 * Which step is in hand and how far the work is. It keeps its height while the steps change, so that nothing round it moves: at a large text
 * it has two lines for the step whether that needs them or not, and one while the person is [typing]. [there]: the computer is, else nobody
 * knows whether somebody is at them. [above]: it stands over the field, and what it opens comes up from there.
 */
@Composable
internal fun ProgressLine(progress: Progress, there: Boolean, typing: Boolean, onClick: () -> Unit, modifier: Modifier = Modifier, above: Boolean = true) {
    val colors = Coy.colors
    val large = largeText
    val stopped = progress.pace == Progress.Pace.Stopped
    val finished = progress.pace == Progress.Pace.Finished
    val figure = progress.far.figure()
    val rests = Fact(text(R.string.todo_stopped), colors.muted, weight = FontWeight.SemiBold).takeIf { stopped }
    val words = if (finished) text(R.string.todo_all_done) else progress.far.inHand.orEmpty()
    val phrase = LocalResources.current.listed(listOfNotNull(figure.heard, rests?.words, words.ifEmpty { null }))
    Pressable(onClick, modifier.fillMaxWidth().semantics { role = Role.Button }, InnerShape, says = text(R.string.show_more)) {
        Row(
            Modifier
                .fillMaxWidth()
                .heightIn(min = TouchSize)
                .padding(horizontal = 10.dp)
                .clearAndSetSemantics { text = AnnotatedString(phrase) },
            Arrangement.spacedBy(8.dp),
            Alignment.CenterVertically,
        ) {
            ProgressMark(progress, there, 16.dp)
            val lines = if (large && !typing) 2 else 1
            val style = Type.body.copy(fontFeatureSettings = "tnum")
            Box(Modifier.weight(1f), Alignment.CenterStart) {
                // It holds the room for all the lines, however few the words need.
                Text("", style = style, minLines = lines)
                FactsAndText(
                    // Beside a large text there is no room at the end of the line.
                    listOfNotNull(figure, rests.takeIf { large }),
                    words,
                    color = if (stopped || finished || !there) colors.muted else colors.text,
                    style = style,
                    lines = lines,
                )
            }
            if (rests != null && !large) Text(rests.words, color = rests.ink, style = Type.label)
            Glyph(Icons.Unfold, Modifier.rotate(if (above) 180f else 0f), 17.dp, colors.muted)
        }
    }
}

/** The ring, and a check once no step is left. */
@Composable
private fun ProgressMark(progress: Progress, there: Boolean, size: Dp) {
    val colors = Coy.colors
    when (progress.pace) {
        Progress.Pace.Finished -> Glyph(Icons.Check, size = size + 2.dp, tint = colors.success)
        Progress.Pace.Stopped -> StepRing(progress.far.part, size = size, color = colors.muted)
        Progress.Pace.Rests -> StepRing(progress.far.part, size = size, color = if (there) colors.accent else colors.muted)
        Progress.Pace.GoesOn -> StepRing(progress.far.part, size = size, color = if (there) colors.accent else colors.muted, moves = there)
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ProgressSheet(progress: Progress, there: Boolean, onClose: () -> Unit) {
    val colors = Coy.colors
    ModalBottomSheet(
        onDismissRequest = onClose,
        sheetState = rememberBottomSheetState(SheetValue.Hidden, enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded)),
        containerColor = if (colors.dark) colors.band else colors.base,
        scrimColor = colors.scrim,
        dragHandle = null,
    ) { ProgressDetail(progress, there) }
}

/**
 * The whole list. It stands still while the steps change under the eyes of whoever reads it: a step keeps its place and changes its sign
 * ([held]), the list does not get lower, and it stays where it was scrolled to. [unfolded]: with the steps shown that are done.
 */
@Composable
internal fun ProgressDetail(progress: Progress, there: Boolean, modifier: Modifier = Modifier, unfolded: Boolean = false) {
    val before = remember { arrayOfNulls<List<StepGroup>>(1) }
    val groups = remember(progress) { progress.held(before[0]).also { before[0] = it } }
    val held = groups.flatMapTo(HashSet()) { group -> group.steps.map { it.id } }
    var highest by remember(LocalWindowInfo.current.containerSize, LocalDensity.current) { mutableIntStateOf(0) }
    val goesOn = there && progress.pace == Progress.Pace.GoesOn
    Column(
        modifier
            .fillMaxWidth()
            .verticalScroll(rememberScrollState())
            .heightIn(min = with(LocalDensity.current) { highest.toDp() })
            .onSizeChanged { highest = maxOf(highest, it.height) }
            .padding(horizontal = Edge, vertical = 18.dp),
    ) {
        Head(progress, there)
        groups.forEach { group ->
            val name =
                when (val heading = group.heading) {
                    StepGroup.Heading.None -> null
                    is StepGroup.Heading.Phase -> heading.name
                    StepGroup.Heading.Others -> text(R.string.todo)
                }
            if (name != null) Heading(name)
            group.steps.forEach { StepRow(it, goesOn) }
        }
        val dropped = progress.dropped.filter { it.id !in held }
        val done = progress.done.filter { it.id !in held }
        // They belong to no phase, least of all to the last one above them.
        val apart = groups.any { it.heading != StepGroup.Heading.None } && dropped.size + done.size > 0
        Column(Modifier.padding(top = if (apart) 10.dp else 0.dp)) {
            dropped.forEach { StepRow(it, goesOn) }
            if (done.isNotEmpty()) DoneSteps(done, unfolded)
        }
        if (progress.agents.isNotEmpty()) {
            Hairline(Modifier.padding(top = 10.dp))
            Heading(text(R.string.agents))
            progress.agents.forEach { AgentRow(it, there) }
        }
    }
}

@Composable
private fun Head(progress: Progress, there: Boolean) {
    val far = progress.far
    val title = if (progress.pace == Progress.Pace.Finished) text(R.string.todo_all_done) else text(R.string.todo_done_of, far.done, far.of)
    Row(Modifier.fillMaxWidth().padding(bottom = 8.dp), Arrangement.spacedBy(12.dp)) {
        BesideLine(Type.title, Modifier.width(MARK.withText())) { ProgressMark(progress, there, MARK) }
        Text(title, Modifier.weight(1f).semantics { heading() }, style = Type.title)
        if (progress.pace == Progress.Pace.Stopped) {
            BesideLine(Type.title) { Text(text(R.string.todo_stopped), color = Coy.colors.muted, style = Type.label) }
        }
    }
}

@Composable
private fun Heading(name: String) =
    Text(name, Modifier.padding(top = 12.dp, bottom = 4.dp).semantics { heading() }, color = Coy.colors.muted, style = Type.label.breaking)

/** The signs of a list stand one below the other, and so wide is their column. */
private val MARK = 18.dp

@Composable
private fun StepRow(step: Step, goesOn: Boolean) {
    val colors = Coy.colors
    val state =
        when (step.state) {
            Step.State.Open -> null

            Step.State.InHand -> text(R.string.working)

            Step.State.Done -> text(R.string.turn_complete)

            // It says so itself.
            Step.State.Dropped -> null
        }
    Row(
        Modifier.fillMaxWidth().padding(vertical = 5.dp).semantics(mergeDescendants = true) { if (state != null) stateDescription = state },
        Arrangement.spacedBy(12.dp),
    ) {
        BesideLine(Type.body, Modifier.width(MARK.withText())) {
            when (step.state) {
                Step.State.InHand -> Dot(if (goesOn) colors.accent else colors.muted, filled = true)
                Step.State.Open -> Dot(colors.muted, filled = false)
                Step.State.Done -> Glyph(Icons.Check, size = MARK, tint = colors.muted)
                Step.State.Dropped -> Glyph(Icons.Minus, size = MARK, tint = colors.muted)
            }
        }
        val over = step.state == Step.State.Done || step.state == Step.State.Dropped
        val dropped = @Composable { if (step.state == Step.State.Dropped) Text(text(R.string.todo_dropped), color = colors.muted, style = Type.meta) }
        Column(Modifier.weight(1f)) {
            Text(
                step.words,
                color = if (over) colors.muted else colors.text,
                fontWeight = if (step.state == Step.State.InHand) FontWeight.SemiBold else null,
                style = Type.body.breaking,
            )
            if (step.note != null) Text(step.note, color = colors.muted, style = Type.meta.breaking)
            if (largeText) dropped()
        }
        if (!largeText) BesideLine(Type.body) { dropped() }
    }
}

@Composable
private fun Dot(ink: Color, filled: Boolean) = Canvas(Modifier.size(9.dp.withText())) {
    val wide = 1.5.dp.toPx()
    if (filled) drawCircle(ink) else drawCircle(ink, (size.minDimension - wide) / 2, style = Stroke(wide))
}

/** The steps that are done, folded to one line with their count. */
@Composable
private fun DoneSteps(done: List<Step>, unfolded: Boolean) {
    val colors = Coy.colors
    var open by remember { mutableStateOf(unfolded) }
    val state = text(if (open) R.string.show_less else R.string.show_more)
    Pressable({ open = !open }, Modifier.fillMaxWidth().semantics { stateDescription = state }, InnerShape) {
        Row(Modifier.fillMaxWidth().heightIn(min = TouchSize), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            Box(Modifier.width(MARK.withText()), Alignment.Center) { Glyph(Icons.Check, size = MARK, tint = colors.muted) }
            Text(text(R.string.todo_done, done.size), Modifier.weight(1f, fill = false), color = colors.muted, style = Type.body)
            Glyph(Icons.Unfold, Modifier.rotate(if (open) 180f else 0f), 17.dp, colors.muted)
        }
    }
    if (open) done.forEach { StepRow(it, goesOn = false) }
}

/** How far an agent is that works beside the conversation's own. */
@Composable
private fun AgentRow(agent: AgentProgress, there: Boolean) {
    val colors = Coy.colors
    val far = agent.far
    Row(Modifier.fillMaxWidth().padding(vertical = 5.dp).semantics(mergeDescendants = true) {}, Arrangement.spacedBy(12.dp)) {
        BesideLine(Type.body, Modifier.width(MARK.withText())) {
            if (far != null) {
                StepRing(far.part, size = 16.dp, color = if (there) colors.accent else colors.muted, moves = there && !agent.waits)
            } else {
                WorkingMark(size = 15.dp)
            }
        }
        FactsAndText(
            listOfNotNull(far?.figure(colors.text), Fact(agent.name, colors.text, weight = FontWeight.SemiBold)),
            far?.inHand.orEmpty(),
            Modifier.weight(1f),
            color = colors.muted,
            style = Type.body.copy(fontFeatureSettings = "tnum"),
            lines = if (largeText) 3 else 1,
        )
    }
}
