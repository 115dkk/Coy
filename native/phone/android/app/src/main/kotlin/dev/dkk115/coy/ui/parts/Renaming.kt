package dev.dkk115.coy.ui.parts

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.BasicAlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.ui.settings.Framed
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text

/** Asks for another name of a task. */
@Composable
internal fun Renaming(name: String, onName: (String) -> Unit, onClose: () -> Unit) {
    val done: (String) -> Unit = {
        if (it != name) onName(it)
        onClose()
    }
    Naming(text(R.string.rename_task), text(R.string.task_name), text(R.string.save), done, onClose, name)
}

/**
 * Asks for a name. The one that is there already is marked, so that typing takes its place. [wrong] says why the last one did not do, and while it is
 * [busy] with one it takes no other.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun Naming(
    title: String,
    label: String,
    does: String,
    onName: (String) -> Unit,
    onClose: () -> Unit,
    name: String = "",
    wrong: String? = null,
    busy: Boolean = false,
) {
    val colors = Coy.colors
    val shape = RoundedCornerShape(24.dp)
    val field = remember { TextFieldState(name, TextRange(0, name.length)) }
    val keys = remember { FocusRequester() }
    LaunchedEffect(Unit) { keys.requestFocus() }
    val done = {
        val typed = field.text.toString().trim()
        if (typed.isNotEmpty() && !busy) onName(typed)
    }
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
            Text(title, Modifier.semantics { heading() }, style = Type.title)
            Framed(field, label, "", code = false, Modifier.focusRequester(keys), onDone = done)
            if (wrong != null) Text(wrong, color = colors.danger, style = Type.body)
            Choices(ranked = false) {
                Act(text(R.string.cancel), onClose)
                Act(does, done, look = Look.Tinted, enabled = field.text.isNotBlank() && !busy)
            }
        }
    }
}
