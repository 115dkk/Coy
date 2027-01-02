package dev.dkk115.coy.ui.parts

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.BasicSecureTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.TextObfuscationMode
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type

/** A field for what nobody is to see. The keyboard learns nothing from it, and nothing can be copied out of it. */
@Composable
internal fun Hidden(typed: TextFieldState, hint: String, seen: Boolean, onSend: () -> Unit, modifier: Modifier, key: ImeAction = ImeAction.Send) {
    val colors = Coy.colors
    val style = Type.reading.copy(color = colors.text)
    BasicSecureTextField(
        typed,
        modifier.semantics { contentDescription = hint },
        textStyle = style,
        keyboardOptions = KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false, KeyboardType.Password, key),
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
