package dev.dkk115.coy.ui.parts

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type

/** What belongs together in the settings, under its name. */
@Composable
fun Group(name: String?, modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    Column(modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
        if (name != null) Text(name, Modifier.semantics { heading() }, color = Coy.colors.muted, style = Type.label)
        content()
    }
}

/** An entry of the settings. [under]: what there is to say of it, and [more] beside that. [onClick]: it leads somewhere, or does something. */
@Composable
fun Line(
    title: String,
    modifier: Modifier = Modifier,
    under: String? = null,
    more: String? = null,
    icon: ImageVector? = null,
    tint: Color = Coy.colors.text,
    leads: Boolean = true,
    onClick: (() -> Unit)? = null,
) {
    val row = @Composable {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(start = 14.dp, end = 10.dp, top = 10.dp, bottom = 10.dp),
            Arrangement.spacedBy(10.dp),
            Alignment.CenterVertically,
        ) {
            if (icon != null) Glyph(icon, size = 20.dp, tint = tint)
            Column(Modifier.weight(1f), Arrangement.spacedBy(1.dp)) {
                Text(title, color = tint, style = Type.entry.breaking)
                Facts(facts(under, more), color = Coy.colors.muted, style = Type.body.breaking)
            }
            if (onClick != null && leads) Glyph(Icons.Right, size = 18.dp, tint = Coy.colors.muted)
        }
    }
    if (onClick == null) Box(modifier.fillMaxWidth().semantics(mergeDescendants = true) {}) { row() } else Pressable(onClick, modifier.fillMaxWidth()) { row() }
}

/** Something that is on or off. The whole line switches it. */
@Composable
fun SwitchLine(title: String, under: String?, on: Boolean, onChange: (Boolean) -> Unit, modifier: Modifier = Modifier) {
    val colors = Coy.colors
    Row(
        modifier
            .fillMaxWidth()
            .toggleable(on, role = Role.Switch, onValueChange = onChange)
            .heightIn(min = 56.dp)
            .padding(horizontal = 14.dp, vertical = 10.dp),
        Arrangement.spacedBy(14.dp),
    ) {
        Column(Modifier.weight(1f).align(Alignment.CenterVertically), Arrangement.spacedBy(2.dp)) {
            Text(title, style = Type.entry.breaking)
            if (under != null) Text(under, color = colors.muted, style = Type.body.breaking)
        }
        Switch(
            on,
            onCheckedChange = null,
            colors =
                SwitchDefaults.colors(
                    checkedThumbColor = colors.onFill,
                    checkedTrackColor = colors.fill,
                    uncheckedThumbColor = colors.muted,
                    uncheckedTrackColor = colors.plate,
                    uncheckedBorderColor = colors.border,
                ),
        )
    }
}

/** Lines in one card, with a hair between them. */
@Composable
fun Lines(vararg lines: @Composable () -> Unit, modifier: Modifier = Modifier) {
    Card(modifier, padding = 0.dp) {
        lines.forEachIndexed { place, line ->
            if (place > 0) Hairline(Modifier.padding(start = 14.dp))
            line()
        }
    }
}
