package dev.dkk115.coy.ui.conversation

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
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
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.ui.parts.IconAct
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text

/**
 * The field for a message, which grows with it. While the agent works and nothing is typed its button stops the work; with a text there are
 * both, for the message waits for the turn to end.
 */
@Composable
fun Composer(field: TextFieldState, hint: String, onSend: () -> Unit, modifier: Modifier = Modifier, onStop: (() -> Unit)? = null, files: FieldFiles? = null) {
    val colors = Coy.colors
    val typed by remember(field) { derivedStateOf { field.text.isNotBlank() } }
    val filled = typed || files?.pieces.orEmpty().isNotEmpty()
    Column(
        modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(26.dp))
            .background(colors.composer)
            .border(1.dp, colors.border, RoundedCornerShape(26.dp)),
    ) {
        if (files != null && files.pieces.isNotEmpty()) PieceRow(files)
        Row(Modifier.fillMaxWidth().padding(end = 2.dp), verticalAlignment = Alignment.Bottom) { Writing(field, hint, onSend, filled, onStop, files) }
    }
}

@Composable
private fun RowScope.Writing(field: TextFieldState, hint: String, onSend: () -> Unit, filled: Boolean, onStop: (() -> Unit)?, files: FieldFiles?) {
    val colors = Coy.colors
    // As high as a field of one line: the buttons stand beside the last line, in the middle of it.
    val line = with(LocalDensity.current) { Type.title.lineHeight.toDp() } + 26.dp
    val place = Modifier.padding(vertical = ((line - TouchSize) / 2).coerceAtLeast(0.dp))
    if (files != null) Plus(files, place.padding(start = 2.dp))
    Field(
        field,
        hint,
        Modifier.weight(1f).padding(start = if (files == null) 18.dp else 2.dp, top = 13.dp, bottom = 13.dp, end = 4.dp),
        onSend = { if (filled) onSend() },
    )
    if (onStop != null) {
        IconAct(Icons.Stop, text(R.string.stop), onStop, place, plate = colors.plate, iconSize = 24.dp)
    }
    if (onStop == null || filled) {
        IconAct(
            Icons.Up,
            text(R.string.send),
            onSend,
            place,
            enabled = filled,
            tint = if (filled) colors.onFill else colors.muted,
            plate = if (filled) colors.fill else colors.plate,
            iconSize = 20.dp,
        )
    }
}

/** Text that is typed, over as many lines as [highest] has room for. */
@Composable
fun Field(field: TextFieldState, hint: String, modifier: Modifier = Modifier, highest: Dp = fieldHeight(), lines: Int = 1, onSend: (() -> Unit)? = null) {
    val colors = Coy.colors
    val style = Type.reading.copy(color = colors.text, lineHeight = Type.title.lineHeight)
    BasicTextField(
        state = field,
        modifier =
            modifier
                .defaultMinSize(minHeight = TouchSize - 24.dp)
                .heightIn(max = highest)
                .semantics { contentDescription = hint }
                // On a keyboard of its own Enter makes a line, as the phone's does, and Ctrl sends.
                .onPreviewKeyEvent { event ->
                    val sends = onSend != null && event.key == Key.Enter && event.isCtrlPressed
                    if (sends && event.type == KeyEventType.KeyDown) onSend()
                    sends
                },
        textStyle = style,
        lineLimits = TextFieldLineLimits.MultiLine(minHeightInLines = lines),
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
        cursorBrush = SolidColor(colors.accent),
        decorator = { inner ->
            Box {
                if (field.text.isEmpty()) Text(hint, color = colors.muted, style = style)
                inner()
            }
        },
    )
}

/** A third of the screen: what is answered to has to stay in sight. */
@Composable
private fun fieldHeight(): Dp = (LocalWindowInfo.current.containerDpSize.height * 0.3f).coerceIn(96.dp, 220.dp)
