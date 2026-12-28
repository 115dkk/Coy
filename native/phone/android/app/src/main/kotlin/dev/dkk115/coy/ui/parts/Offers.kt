package dev.dkk115.coy.ui.parts

import androidx.compose.foundation.layout.Box
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text

/** What can be done besides, by name. */
@Composable
internal fun Offers(all: List<Further>, open: Boolean, onClose: () -> Unit) {
    val colors = Coy.colors
    DropdownMenu(open, onClose, containerColor = if (colors.dark) colors.band else colors.base) {
        all.forEach { one ->
            DropdownMenuItem(
                { Text(one.name, style = Type.entry) },
                {
                    onClose()
                    one.act()
                },
                leadingIcon = one.icon?.let { icon -> { Glyph(icon, size = 20.dp, tint = colors.muted) } },
            )
        }
    }
}

/** The button at the end of a bar that leads to them. */
@Composable
internal fun OffersAct(all: List<Further>) {
    if (all.isEmpty()) return
    var open by remember { mutableStateOf(false) }
    Box {
        IconAct(Icons.More, text(R.string.show_more), { open = true }, tint = Coy.colors.muted)
        Offers(all, open) { open = false }
    }
}
