package dev.dkk115.coy.ui.parts

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.BasicAlertDialog
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text

/** Asked once, over the screen, before something is done that reaches far or takes something away ([danger]). [stay]: the button that leaves all as it is. */
@Composable
internal fun Confirming(
    title: String,
    what: String,
    button: String,
    onConfirm: () -> Unit,
    onClose: () -> Unit,
    danger: Boolean = true,
    stay: String = text(R.string.cancel),
) {
    val colors = Coy.colors
    val shape = RoundedCornerShape(24.dp)
    BasicAlertDialog(onClose) {
        Column(
            Modifier
                .padding(20.dp)
                .widthIn(max = 420.dp)
                .fillMaxWidth()
                .clip(shape)
                .background(if (colors.dark) colors.band else colors.base)
                .border(1.dp, colors.borderMuted, shape)
                .padding(20.dp),
            Arrangement.spacedBy(16.dp),
        ) {
            Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp)) {
                Text(title, Modifier.semantics { heading() }, style = Type.title)
                Text(what, color = colors.muted, style = Type.body.breaking)
            }
            Choices(ranked = false) {
                Act(stay, onClose)
                Act(button, onConfirm, look = if (danger) Look.Danger else Look.Tinted)
            }
        }
    }
}
