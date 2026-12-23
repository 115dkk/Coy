package dev.dkk115.coy.ui.conversation

import android.content.ClipData
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.toClipEntry
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.ui.parts.IconAct
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.words.text
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Copies [what], and shows for a moment that it did. */
@Composable
fun CopyAct(says: String, modifier: Modifier = Modifier, what: () -> String) {
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    var copied by remember { mutableStateOf(false) }
    if (copied) {
        LaunchedEffect(Unit) {
            delay(1_600)
            copied = false
        }
    }
    val colors = Coy.colors
    IconAct(
        icon = if (copied) Icons.Check else Icons.Copy,
        says = if (copied) text(R.string.copied) else says,
        onClick = {
            scope.launch { clipboard.setClipEntry(ClipData.newPlainText("Coy", what()).toClipEntry()) }
            copied = true
        },
        modifier = modifier,
        tint = if (copied) colors.success else colors.muted,
        iconSize = 18.dp,
    )
}
