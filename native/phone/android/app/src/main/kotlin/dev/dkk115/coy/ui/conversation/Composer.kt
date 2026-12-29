package dev.dkk115.coy.ui.conversation

import android.content.ContentResolver
import android.net.Uri
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.content.contentReceiver
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.foundation.text.input.OutputTransformation
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.InterceptPlatformTextInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.ui.parts.IconAct
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.parts.roomOverKeyboard
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.LocalMotion
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text

private val SHAPE = RoundedCornerShape(26.dp)

/** Above and below the text. */
private val AROUND = 13.dp

/**
 * The field for a message, which grows with it: the one of a conversation, and that for a new task. While the agent works and nothing is
 * typed its button stops the work; with a text there are both, for the message waits for the turn to end.
 *
 * [name] is what a screen reader calls the field, and [goes] what it calls the arrow. [covered]: something else is over the screen, for which
 * the keyboard goes; it comes back after that. [under]: what can be chosen for the message, on one line of any length where it is told so. It
 * stands under the text while the field has the [keys] or something is written, and takes no room before. [names]: what the message can name;
 * null while the computer is away. [commands]: what can be given here instead of a message.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun Composer(
    field: TextFieldState,
    hint: String,
    files: FieldFiles,
    onSend: () -> Unit,
    modifier: Modifier = Modifier,
    name: String = hint,
    goes: String = text(R.string.send),
    onStop: (() -> Unit)? = null,
    keys: Keys = remember { Keys() },
    covered: Boolean = false,
    names: Names? = null,
    commands: Commands? = null,
    under: (@Composable (oneLine: Boolean) -> Unit)? = null,
) {
    val colors = Coy.colors
    val typed by remember(field) { derivedStateOf { field.text.isNotBlank() } }
    val filled = typed || files.pieces.any { it.goes }
    val receiving = rememberReceiving(files.add)
    Follow(keys, covered || files.add.open || files.add.away)
    val shows = remember(names, keys, colors) { dressed(names, keys, colors) }
    // A text from before may name skills that nobody has asked for yet.
    val signs by remember(field) { derivedStateOf { SKILL_SIGN in field.text || field.text.startsWith('/') } }
    LaunchedEffect(names, signs) { if (signs && names != null && names.known == null) names.read() }
    Column(
        modifier
            .fillMaxWidth()
            .contentReceiver(receiving)
            .clip(SHAPE)
            .background(colors.composer)
            .border(1.dp, if (receiving.over) colors.accent else colors.border, SHAPE),
    ) {
        // Beside the pictures there is no room for a second row then.
        val short = !roomOverKeyboard()
        val beside = under.takeIf { short && files.pieces.isNotEmpty() }
        val lists by remember(field) { derivedStateOf { slashIn(field.text) != null || signAt(field.text, field.selection) != null } }
        // Where the room is short a list has all of it but for the line that is typed.
        val tight = short && lists && keys.here && names != null
        if (names != null) NameList(field, names, keys, short, Modifier.weight(2f, fill = false))
        // With files it is a message.
        if (commands != null && files.pieces.isEmpty()) {
            CommandList(field, names ?: remember { Names() }, commands, keys, short, Modifier.weight(2f, fill = false))
        }
        Pieces(files, short, beside)
        // Of a long text less is seen where the room is short: it can be scrolled, and what stands above and under it cannot.
        val high = if (tight) Modifier.heightIn(max = oneLine()) else Modifier.weight(1f, fill = false)
        Row(high.fillMaxWidth().padding(end = 2.dp), verticalAlignment = Alignment.Bottom) {
            Writing(field, hint, name, goes, onSend, filled, onStop, files, keys, shows)
        }
        if (under != null && beside == null && !tight) {
            val written by remember(field) { derivedStateOf { field.text.isNotEmpty() } }
            Unfolded(rememberUnfolding(keys, held = written || files.pieces.isNotEmpty() || keys.due)) {
                if (short) {
                    Box(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 10.dp).padding(bottom = 4.dp)) { under(true) }
                } else {
                    under(false)
                }
            }
        }
    }
    if (files.add.open) {
        AddSheet(files.add, files.where, names) { sign ->
            field.begin(sign)
            files.add.open = false
            keys.want()
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun rememberReceiving(add: Adding): Receiving {
    val context = LocalContext.current
    val now by rememberUpdatedState(add)
    return remember(context) { Receiving(context.packageName, { context.contentResolver.kindOf(it) }) { now } }
}

private fun ContentResolver.kindOf(at: Uri): String? = try {
    getType(at)
} catch (_: RuntimeException) {
    // The app that has it does not say.
    null
}

/** The first of the pieces makes room for itself, and the last gives it back. */
@Composable
private fun Pieces(files: FieldFiles, short: Boolean, beside: (@Composable (oneLine: Boolean) -> Unit)?) {
    if (!LocalMotion.current) {
        if (files.pieces.isNotEmpty()) PieceRow(files, short, beside)
        return
    }
    val last = remember { arrayOf(files) }
    if (files.pieces.isNotEmpty()) last[0] = files
    AnimatedVisibility(
        files.pieces.isNotEmpty(),
        enter = fadeIn() + expandVertically(expandFrom = Alignment.Top),
        exit = fadeOut() + shrinkVertically(shrinkTowards = Alignment.Top),
    ) { PieceRow(last[0], short, beside) }
}

@Composable
private fun RowScope.Writing(
    field: TextFieldState,
    hint: String,
    name: String,
    goes: String,
    onSend: () -> Unit,
    filled: Boolean,
    onStop: (() -> Unit)?,
    files: FieldFiles,
    keys: Keys,
    shows: OutputTransformation,
) {
    val place = besideLastLine()
    IconAct(Icons.Plus, text(R.string.add_to_message), { files.add.open = true }, place.padding(start = 2.dp), tint = Coy.colors.muted)
    InterceptPlatformTextInput(TellsKinds) {
        Field(
            field,
            hint,
            Modifier.weight(1f).has(keys),
            onSend = { if (filled) onSend() },
            name = name,
            around = PaddingValues(start = 2.dp, top = AROUND, bottom = AROUND, end = 4.dp),
            shows = shows,
        )
    }
    if (onStop != null) StopAct(onStop, place)
    if (onStop == null || filled) SendAct(goes, onSend, filled, place)
}

/** As high as a field of one line: the buttons stand beside the last line, in the middle of it. */
@Composable
private fun besideLastLine(): Modifier = Modifier.padding(vertical = ((oneLine() - TouchSize) / 2).coerceAtLeast(0.dp))

/** So high is a field of one line. */
@Composable
@ReadOnlyComposable
private fun oneLine(): Dp = with(LocalDensity.current) { Type.title.lineHeight.toDp() } + AROUND * 2

@Composable
private fun StopAct(onStop: () -> Unit, place: Modifier) = IconAct(Icons.Stop, text(R.string.stop), onStop, place, plate = Coy.colors.plate, iconSize = 24.dp)

@Composable
private fun SendAct(goes: String, onSend: () -> Unit, ready: Boolean, place: Modifier) {
    val colors = Coy.colors
    IconAct(
        Icons.Up,
        goes,
        onSend,
        place,
        enabled = ready,
        tint = if (ready) colors.onFill else colors.muted,
        plate = if (ready) colors.fill else colors.plate,
        iconSize = 20.dp,
    )
}

/**
 * A field of the same look for words alone. [ready]: what is typed can go now. [onStop]: something is on its way that this ends, and its button
 * stands in the place of the arrow until then.
 */
@Composable
internal fun PlainComposer(
    field: TextFieldState,
    hint: String,
    ready: Boolean,
    onSend: () -> Unit,
    modifier: Modifier = Modifier,
    onStop: (() -> Unit)? = null,
    keys: Keys = remember { Keys() },
    covered: Boolean = false,
) {
    val colors = Coy.colors
    val typed by remember(field) { derivedStateOf { field.text.isNotBlank() } }
    val goes = typed && ready && onStop == null
    Follow(keys, covered)
    Row(
        modifier
            .fillMaxWidth()
            .clip(SHAPE)
            .background(colors.composer)
            .border(1.dp, colors.border, SHAPE)
            .padding(end = 2.dp),
        verticalAlignment = Alignment.Bottom,
    ) {
        Field(
            field,
            hint,
            Modifier.weight(1f).has(keys),
            onSend = { if (goes) onSend() },
            around = PaddingValues(start = 18.dp, top = AROUND, bottom = AROUND, end = 4.dp),
        )
        val place = besideLastLine()
        if (onStop != null) StopAct(onStop, place) else SendAct(text(R.string.send), onSend, goes, place)
    }
}

/**
 * Text that is typed, over as many lines as [highest] has room for. A touch on what is [around] it is one on the text. [style] is what it is
 * set in; the keys are those for sentences unless [keyboard] says otherwise, and [onKey] is what its Enter does then. [takes]: what of the
 * typed text gets in. [shows]: how it looks.
 */
@Composable
fun Field(
    field: TextFieldState,
    hint: String,
    modifier: Modifier = Modifier,
    highest: Dp = fieldHeight(),
    lines: Int = 1,
    onSend: (() -> Unit)? = null,
    name: String = hint,
    around: PaddingValues = PaddingValues(0.dp),
    style: TextStyle = Type.reading.copy(lineHeight = Type.title.lineHeight),
    keyboard: KeyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
    onKey: KeyboardActionHandler? = null,
    takes: InputTransformation? = null,
    enabled: Boolean = true,
    shows: OutputTransformation? = null,
) {
    val colors = Coy.colors
    BasicTextField(
        state = field,
        modifier =
            modifier
                .defaultMinSize(minHeight = TouchSize - 24.dp)
                .heightIn(max = highest + around.calculateTopPadding() + around.calculateBottomPadding())
                .semantics { contentDescription = name }
                // On a keyboard of its own Enter makes a line, as the phone's does, and Ctrl sends.
                .onPreviewKeyEvent { event ->
                    val sends = onSend != null && event.key == Key.Enter && event.isCtrlPressed
                    if (sends && event.type == KeyEventType.KeyDown) onSend()
                    sends
                },
        enabled = enabled,
        inputTransformation = takes,
        textStyle = style.copy(color = colors.text),
        lineLimits = TextFieldLineLimits.MultiLine(minHeightInLines = lines),
        keyboardOptions = keyboard,
        onKeyboardAction = onKey,
        cursorBrush = SolidColor(colors.accent),
        outputTransformation = shows,
        decorator = { inner ->
            Box(Modifier.padding(around)) {
                // The hint is words, also where code is written.
                if (field.text.isEmpty()) Text(hint, color = colors.muted, style = style.copy(fontFamily = Type.reading.fontFamily))
                inner()
            }
        },
    )
}

/** A third of the screen: what is answered to has to stay in sight. */
@Composable
private fun fieldHeight(): Dp = (LocalWindowInfo.current.containerDpSize.height * 0.3f).coerceIn(96.dp, 220.dp)
