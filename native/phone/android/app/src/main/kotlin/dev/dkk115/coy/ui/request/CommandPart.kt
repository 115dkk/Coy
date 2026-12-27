package dev.dkk115.coy.ui.request

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicSecureTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.TextObfuscationMode
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Asks
import dev.dkk115.coy.model.Decision
import dev.dkk115.coy.model.Prompt
import dev.dkk115.coy.ui.conversation.Field
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Choices
import dev.dkk115.coy.ui.parts.Hairline
import dev.dkk115.coy.ui.parts.IconAct
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.parts.calmTaps
import dev.dkk115.coy.ui.parts.largeText
import dev.dkk115.coy.ui.parts.roomOverKeyboard
import dev.dkk115.coy.ui.parts.withoutDisguise
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text
import kotlinx.coroutines.flow.collectLatest

/** The command, the last lines that it wrote and its question, as its terminal has them. It stands in [list]. */
@Composable
internal fun Terminal(asks: Asks.Command, list: LazyListState) {
    val code = Type.code.copy(fontSize = Type.body.fontSize, lineHeight = Type.body.lineHeight)
    val sight = remember { BringIntoViewRequester() }
    if (asks.written) {
        // The keyboard comes up over a long command, and the person has to see what they answer.
        LaunchedEffect(sight, list) { snapshotFlow { list.layoutInfo.viewportSize }.collectLatest { sight.bringIntoView() } }
    }
    SelectionContainer {
        Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(Coy.colors.layer1)) {
            Text(remember(asks.command) { withoutDisguise(asks.command) }, Modifier.padding(14.dp), style = code)
            Hairline()
            Column(Modifier.padding(14.dp), Arrangement.spacedBy(2.dp)) {
                asks.before.forEach { line -> Text(remember(line) { withoutDisguise(line) }, color = Coy.colors.muted, style = code) }
                Text(remember(asks.question) { withoutDisguise(asks.question) }, Modifier.bringIntoViewRequester(sight), style = code)
            }
        }
    }
}

/** What can be answered to a command. What is typed is kept by this page alone, and goes with it. */
@Composable
internal fun CommandChoices(asks: Asks.Command, decide: (Decision) -> Unit) {
    val colors = Coy.colors
    if (!asks.takesAnswer) {
        val words = listOfNotNull(R.string.command_deaf, R.string.command_run_again.takeIf { asks.canRunAgain })
        Text(words.map { text(it) }.joinToString(" "), color = colors.muted, style = Type.body)
        if (asks.canRunAgain) Act(text(R.string.run_again), { decide(Decision.RunAgain) }, Modifier.fillMaxWidth(), Look.Filled)
    } else if (asks.written) {
        Writing(asks, decide)
    } else if (asks.yes != null && asks.no != null) {
        Choices(Modifier.calmTaps()) {
            Act(text(R.string.no), { decide(Decision.Typed(asks.no)) })
            Act(text(R.string.yes), { decide(Decision.Typed(asks.yes)) }, look = Look.Filled)
        }
    } else {
        Act(text(R.string.go_on), { decide(Decision.Typed("")) }, Modifier.fillMaxWidth(), Look.Filled)
    }
    // While the person types, what the command asks has to stay in sight.
    if (!roomOverKeyboard(if (largeText) 760.dp else 460.dp)) return
    Choices(Modifier.calmTaps(), ranked = false) {
        Act(text(R.string.stop_command), { decide(Decision.Stop) }, look = Look.Bare)
        Act(text(R.string.dismiss), { decide(Decision.Dismiss) }, look = Look.Bare)
    }
}

@Composable
private fun Writing(asks: Asks.Command, decide: (Decision) -> Unit) {
    val colors = Coy.colors
    val secret = asks.kind.secret
    // Not one that is kept when the app is put away: it may be a password.
    val typed = remember { TextFieldState() }
    // The person sees what they type, or has an answer hidden that nobody took for a secret.
    var seen by remember { mutableStateOf(!secret) }
    val ready = !secret || typed.text.isNotEmpty()
    val send = {
        if (ready) {
            val text = typed.text.toString()
            typed.clearText()
            decide(Decision.Typed(text, secret = secret || !seen))
        }
    }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    val hint =
        when (asks.kind) {
            Prompt.Password -> R.string.password
            Prompt.Code -> R.string.verification_code
            else -> R.string.typed_answer
        }
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = TouchSize)
            .border(1.dp, colors.border, RoundedCornerShape(14.dp))
            .padding(start = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        val room = Modifier.weight(1f).focusRequester(focus)
        if (secret || !seen) {
            Hidden(typed, text(hint), seen, send, room)
        } else {
            Field(
                typed,
                text(hint),
                room.padding(vertical = 12.dp),
                // A shell's answer is no sentence.
                keyboard = KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false, imeAction = ImeAction.Send),
                onKey = { send() },
            )
        }
        val says =
            when {
                !secret -> R.string.private_answer
                seen -> R.string.hide_password
                else -> R.string.show_password
            }
        IconAct(if (seen) Icons.Eye else Icons.EyeOff, text(says), { seen = !seen }, tint = colors.muted)
    }
    Act(text(R.string.enter), send, Modifier.fillMaxWidth(), Look.Filled, enabled = ready)
}

/** A field for what nobody is to see. The keyboard learns nothing from it, and nothing can be copied out of it. */
@Composable
private fun Hidden(typed: TextFieldState, hint: String, seen: Boolean, onSend: () -> Unit, modifier: Modifier) {
    val colors = Coy.colors
    val style = Type.reading.copy(color = colors.text)
    BasicSecureTextField(
        typed,
        modifier.semantics { contentDescription = hint },
        textStyle = style,
        keyboardOptions = KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false, KeyboardType.Password, ImeAction.Send),
        onKeyboardAction = { onSend() },
        cursorBrush = SolidColor(colors.accent),
        textObfuscationMode = if (seen) TextObfuscationMode.Visible else TextObfuscationMode.RevealLastTyped,
        decorator = { inner ->
            Box(Modifier.padding(vertical = 12.dp), Alignment.CenterStart) {
                if (typed.text.isEmpty()) Text(hint, color = colors.muted, style = style)
                inner()
            }
        },
    )
}
