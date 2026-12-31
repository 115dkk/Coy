package dev.dkk115.coy.ui.request

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.mapSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.snapshots.SnapshotStateMap
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Ask
import dev.dkk115.coy.model.Asks
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.Decision
import dev.dkk115.coy.model.Fate
import dev.dkk115.coy.model.Given
import dev.dkk115.coy.model.Lasting
import dev.dkk115.coy.model.Question
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.ui.conversation.Field
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.BesideLine
import dev.dkk115.coy.ui.parts.Card
import dev.dkk115.coy.ui.parts.Choices
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.FateLine
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Hairline
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.InnerShape
import dev.dkk115.coy.ui.parts.LinkLine
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.Pressable
import dev.dkk115.coy.ui.parts.TopBar
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.about
import dev.dkk115.coy.ui.parts.calmTaps
import dev.dkk115.coy.ui.parts.name
import dev.dkk115.coy.ui.parts.receiver
import dev.dkk115.coy.ui.parts.why
import dev.dkk115.coy.ui.parts.withoutDisguise
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.Action
import dev.dkk115.coy.words.clock
import dev.dkk115.coy.words.counted
import dev.dkk115.coy.words.text

@Immutable
data class RequestActions(
    val back: () -> Unit = {},
    val decide: (Decision) -> Unit = {},
    val open: (SessionRef) -> Unit = {},
    /** The field for the person's own words on the question at a place; for a request for leave that at 0 takes the reason. */
    val words: (Int) -> TextFieldState,
)

/**
 * A request, whole: what is asked, why and where, and nothing cut off. [open]: the core still waits for it. What was asked stays to be read
 * when it does not.
 */
@Composable
fun RequestScreen(
    ask: Ask,
    open: Boolean,
    computer: Computer?,
    actions: RequestActions,
    modifier: Modifier = Modifier,
    /** Those that would let its command run without a question from now on. */
    rules: List<String> = emptyList(),
) {
    val colors = Coy.colors
    val request = ask.request
    val picks = rememberPicks()
    val list = rememberLazyListState()
    val fate = ask.fate ?: Fate.TooLate.takeIf { !open }
    Column(
        modifier
            .fillMaxSize()
            .background(colors.sheet)
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)),
    ) {
        TopBar(
            when (val asks = request.asks) {
                is Asks.Leave -> Action.of(asks.tool)?.let { text(R.string.approval_for, text(it.noun)) } ?: text(R.string.approval_needed)
                else -> asks.name()
            },
            text(R.string.back),
            actions.back,
            under = {
                if (computer != null && !computer.there) {
                    LinkLine(computer, lines = 2)
                } else {
                    computer?.let { Text(it.name, color = colors.muted, style = Type.meta, maxLines = 1, overflow = TextOverflow.Ellipsis) }
                }
            },
        )
        Hairline()
        LazyColumn(
            Modifier.weight(1f).fillMaxWidth(),
            list,
            contentPadding = PaddingValues(horizontal = Edge, vertical = 18.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            val column = Modifier.widthIn(max = 640.dp).fillMaxWidth()
            when (val asks = request.asks) {
                is Asks.Leave -> {
                    item { Box(column.padding(bottom = if (asks.change == null) 20.dp else 8.dp)) { Leave(asks) } }
                    // It can have two thousand lines.
                    asks.change?.let { change(it, column) }
                }

                is Asks.Command -> {
                    asks.said?.let { said -> item { Text(said, column.padding(bottom = 14.dp), color = Coy.colors.muted, style = Type.body) } }
                    item { Box(column.padding(bottom = 20.dp)) { Terminal(asks, list) } }
                }

                is Asks.AtTheComputer -> {
                    item { Text(asks.about(), column.padding(bottom = 20.dp), style = Type.title) }
                }

                is Asks.Questions -> {
                    itemsIndexed(asks.questions) { place, question ->
                        Box(column.padding(bottom = 20.dp)) {
                            QuestionPart(question, place, asks.questions.size, picks, actions.words(place), enabled = fate == null || fate == Fate.Failed)
                        }
                    }
                }
            }
            item { Box(column) { About(ask, actions) } }
        }
        Hairline()
        Column(
            Modifier
                .fillMaxWidth()
                .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom))
                .padding(horizontal = 14.dp, vertical = 12.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Column(Modifier.widthIn(max = 640.dp).fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
                if (fate != null && fate != Fate.Failed) {
                    FateLine(fate, there = computer?.there == true, whole = true)
                } else {
                    if (fate == Fate.Failed) Text(text(R.string.decision_failed), color = colors.danger, style = Type.body)
                    Decide(ask, computer, picks, actions, rules)
                }
            }
        }
    }
}

/** The computer has not told yet what waits there. */
@Composable
fun RequestAwaited(computer: Computer, onBack: () -> Unit, modifier: Modifier = Modifier) {
    Column(modifier.fillMaxSize().background(Coy.colors.sheet).windowInsetsPadding(WindowInsets.safeDrawing)) {
        TopBar(computer.name, text(R.string.back), onBack, under = { LinkLine(computer, lines = 2) })
        Hairline()
        // Until it is there, the line under its name says what is waited for.
        if (computer.there) {
            Row(Modifier.fillMaxWidth().padding(top = 48.dp), Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), Alignment.CenterVertically) {
                WorkingMark(color = Coy.colors.muted)
                Text(text(R.string.loading), color = Coy.colors.muted, style = Type.body)
            }
        }
    }
}

@Composable
private fun Leave(asks: Asks.Leave) {
    val target = asks.target
    // The bar says that files are sent, and has no room for where to.
    val above = if (Action.of(asks.tool) == null) asks.name() else asks.receiver
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        if (above != null) Text(above, style = Type.title)
        if (target != null) {
            // Every word of it can be read without scrolling sideways: this is what the person puts their name to.
            SelectionContainer {
                Text(
                    remember(target) { withoutDisguise(target) },
                    Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(Coy.colors.layer1).padding(14.dp),
                    style = Type.code.copy(fontSize = Type.body.fontSize, lineHeight = Type.body.lineHeight),
                )
            }
        }
    }
}

/** Why, where, and in which conversation. */
@Composable
private fun About(ask: Ask, actions: RequestActions) {
    val request = ask.request
    val resources = LocalResources.current
    Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
        resources.why(request)?.let { Fact(text(R.string.why)) { Text(it, style = Type.reading) } }
        val runs = request.asks is Asks.Leave || request.asks is Asks.Command
        request.folder.takeIf { runs }?.let { Fact(text(R.string.folder)) { Text(it, style = Type.code) } }
        request.until?.let { Text(text(R.string.request_answerable_until, resources.clock(it)), color = Coy.colors.muted, style = Type.meta) }
        val session = ask.session
        if (session != null) {
            Pressable({ actions.open(session.ref) }, Modifier.fillMaxWidth(), InnerShape, Coy.colors.plate, says = text(R.string.open_conversation)) {
                Row(
                    Modifier.fillMaxWidth().heightIn(min = TouchSize).padding(start = 14.dp, end = 10.dp, top = 8.dp, bottom = 8.dp),
                    Arrangement.spacedBy(8.dp),
                    Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
                        Text(text(R.string.open_conversation), color = Coy.colors.muted, style = Type.meta)
                        Text(session.title.ifEmpty { text(R.string.new_task) }, style = Type.button, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    Glyph(Icons.Right, size = 18.dp, tint = Coy.colors.muted)
                }
            }
        }
    }
}

@Composable
private fun Fact(name: String, content: @Composable () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
        Text(name, color = Coy.colors.muted, style = Type.label)
        content()
    }
}

/** The options picked for each question, by their places. */
class Picks(val of: SnapshotStateMap<Int, Set<Int>> = mutableStateMapOf()) {
    fun pick(question: Int, option: Int, several: Boolean) {
        val before = of[question].orEmpty()
        of[question] =
            if (!several) {
                setOf(option)
            } else if (option in before) {
                before - option
            } else {
                before + option
            }
    }
}

@Composable
private fun rememberPicks(): Picks = rememberSaveable(
    saver =
        mapSaver(
            save = { picks -> picks.of.entries.associate { (question, options) -> "$question" to options.toIntArray() } },
            restore = { saved ->
                Picks().apply { saved.forEach { (question, options) -> of[question.toInt()] = (options as IntArray).toSet() } }
            },
        ),
) { Picks() }

/** What the person has answered so far, a question each. Their own words take the place of what they picked. */
internal fun answers(questions: List<Question>, picks: Picks, words: (Int) -> CharSequence): List<Given?> = questions.mapIndexed { place, question ->
    val own = words(place).trim().toString()
    val picked = picks.of[place].orEmpty().sorted().mapNotNull { question.options.getOrNull(it)?.label }
    if (own.isNotEmpty()) {
        Given(emptyList(), own)
    } else if (picked.isNotEmpty()) {
        Given(picked, null)
    } else {
        null
    }
}

@Composable
private fun QuestionPart(question: Question, place: Int, of: Int, picks: Picks, words: TextFieldState, enabled: Boolean) {
    val colors = Coy.colors
    val picked = picks.of[place].orEmpty()
    // One answer to a question: whoever writes one has not picked another.
    LaunchedEffect(words) { snapshotFlow { words.text.isNotBlank() }.collect { if (it) picks.of.remove(place) } }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        val header = listOfNotNull("${place + 1}/$of".takeIf { of > 1 }, question.header.takeIf { of > 1 }).joinToString("  ")
        if (header.isNotEmpty()) Text(header, color = colors.muted, style = Type.label)
        Text(question.text, Modifier.padding(bottom = 4.dp).semantics { heading() }, style = Type.title)
        if (question.several) Text(text(R.string.pick_several), color = colors.muted, style = Type.meta)
        question.options.forEachIndexed { at, option ->
            OptionPart(option.label, option.description, at in picked, question.several, at == question.recommended, enabled) {
                words.clearText()
                picks.pick(place, at, question.several)
            }
        }
        if (enabled || words.text.isNotEmpty()) {
            Field(
                words,
                text(R.string.own_answer),
                Modifier
                    .fillMaxWidth()
                    .border(1.dp, if (words.text.isNotBlank()) colors.accent else colors.border, RoundedCornerShape(14.dp))
                    .padding(14.dp),
            )
        }
    }
}

@Composable
private fun OptionPart(label: String, description: String?, picked: Boolean, several: Boolean, recommended: Boolean, enabled: Boolean, onPick: () -> Unit) {
    val colors = Coy.colors
    val shape = RoundedCornerShape(14.dp)
    val press =
        if (several) {
            Modifier.toggleable(picked, enabled, Role.Checkbox) { onPick() }
        } else {
            Modifier.selectable(picked, enabled, Role.RadioButton, onClick = onPick)
        }
    Row(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(if (picked) colors.accentPlate else Color.Transparent)
            .border(if (picked) 1.5.dp else 1.dp, if (picked) colors.accent else colors.border, shape)
            .then(press)
            .padding(horizontal = 14.dp, vertical = 14.dp),
        Arrangement.spacedBy(12.dp),
    ) {
        BesideLine(Type.entry) { Tick(picked, several) }
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), itemVerticalAlignment = Alignment.CenterVertically) {
                Text(label, style = Type.entry)
                if (recommended) Text(text(R.string.recommended), color = colors.accent, style = Type.label)
            }
            if (description != null) Text(description, color = colors.muted, style = Type.body)
        }
    }
}

/** Round where one option takes the place of another, square where they add up. */
@Composable
private fun Tick(picked: Boolean, several: Boolean) {
    val colors = Coy.colors
    val shape = if (several) RoundedCornerShape(6.dp) else CircleShape
    if (picked) {
        Box(Modifier.size(20.dp).background(colors.accent, shape), Alignment.Center) { Glyph(Icons.Check, size = 15.dp, tint = colors.sheet) }
    } else {
        Box(Modifier.size(20.dp).border(1.5.dp, colors.borderStrong, shape))
    }
}

@Composable
private fun Decide(ask: Ask, computer: Computer?, picks: Picks, actions: RequestActions, rules: List<String>) {
    val colors = Coy.colors
    val touch = LocalHapticFeedback.current
    val decide = { decision: Decision ->
        touch.performHapticFeedback(if (decision is Decision.Deny || decision == Decision.Stop) HapticFeedbackType.Reject else HapticFeedbackType.Confirm)
        actions.decide(decision)
    }
    when (val asks = ask.request.asks) {
        is Asks.Questions -> {
            val given = answers(asks.questions, picks) { actions.words(it).text }
            val left = given.count { it == null }
            if (left in 1..<given.size) Text(counted(R.plurals.questions_left, left), color = colors.muted, style = Type.meta)
            Choices(Modifier.calmTaps()) {
                Act(text(R.string.dismiss), { decide(Decision.Dismiss) })
                Act(text(R.string.send_answers), { decide(Decision.Answers(given)) }, look = Look.Filled, enabled = left < given.size)
            }
        }

        is Asks.Command -> {
            CommandChoices(asks, decide)
        }

        is Asks.AtTheComputer -> {
            Text(text(R.string.at_the_computer, computer?.name.orEmpty()), color = colors.muted, style = Type.body)
            Act(text(R.string.deny), { decide(Decision.Deny()) }, Modifier.fillMaxWidth())
        }

        is Asks.Leave -> {
            LeaveChoices(asks, actions.words(0), rules, decide)
        }
    }
}

/** What a request for leave offers besides yes and no, folded away since it is seldom meant. */
@Composable
private fun LeaveChoices(asks: Asks.Leave, reason: TextFieldState, rules: List<String>, decide: (Decision) -> Unit) {
    val colors = Coy.colors
    var more by rememberSaveable { mutableStateOf(false) }
    var writes by rememberSaveable { mutableStateOf(reason.text.isNotBlank()) }
    if (writes) {
        Field(
            reason,
            text(R.string.reason_hint),
            Modifier.fillMaxWidth().border(1.dp, colors.border, RoundedCornerShape(14.dp)).padding(14.dp),
        )
        Choices(Modifier.calmTaps()) {
            Act(text(R.string.back), { writes = false }, look = Look.Bare)
            Act(text(R.string.deny), { decide(Decision.Deny(reason.text.toString())) }, enabled = reason.text.isNotBlank())
        }
        return
    }
    if (more) {
        Card(padding = 4.dp) {
            if (rules.isNotEmpty()) MoreRow(text(R.string.allow_these, rules.joinToString(", ")), null) { decide(Decision.AllowBy(rules)) }
            asks.lasting?.let { lasting ->
                val (name, means) =
                    when (lasting) {
                        Lasting.Session if Action.of(asks.tool) == Action.Command -> R.string.allow_commands to null
                        Lasting.Session -> R.string.allow_session to R.string.allow_session_means
                        Lasting.Agent -> R.string.allow_agent to R.string.allow_agent_means
                        Lasting.Always -> R.string.allow_always to R.string.allow_always_means
                    }
                // For the person's own browser it holds for the one site, as the question says.
                val told = means.takeIf { Action.of(asks.tool) != Action.OwnBrowser }
                MoreRow(text(name), told?.let { text(it) }) { decide(Decision.AllowLasting) }
            }
            MoreRow(text(R.string.deny_with_reason), null) {
                more = false
                writes = true
            }
        }
    }
    Choices(Modifier.calmTaps()) {
        Act(text(R.string.deny), { decide(Decision.Deny()) })
        Act(text(R.string.allow_once), { decide(Decision.Allow) }, look = Look.Filled)
    }
    Act(text(if (more) R.string.show_less else R.string.other_choices), { more = !more }, Modifier.fillMaxWidth(), Look.Bare)
}

@Composable
private fun MoreRow(name: String, means: String?, onClick: () -> Unit) {
    Pressable(onClick, Modifier.fillMaxWidth(), RoundedCornerShape(14.dp)) {
        Column(
            Modifier.fillMaxWidth().heightIn(min = TouchSize).padding(horizontal = 12.dp, vertical = 11.dp),
            Arrangement.spacedBy(2.dp, Alignment.CenterVertically),
        ) {
            Text(name, style = Type.button)
            if (means != null) Text(means, color = Coy.colors.muted, style = Type.meta)
        }
    }
}
