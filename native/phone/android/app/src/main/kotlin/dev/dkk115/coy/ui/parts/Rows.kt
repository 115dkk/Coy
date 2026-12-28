package dev.dkk115.coy.ui.parts

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.disabled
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

/**
 * An entry of the settings. [under]: what there is to say of it, and [more] beside that; [below]: what does not stand in a line with them.
 * [onClick]: it leads somewhere, or does something. [mark]: the sign for that at its end, in whose place [busy] shows that it is under way.
 */
@Composable
fun Line(
    title: String,
    modifier: Modifier = Modifier,
    under: String? = null,
    more: String? = null,
    icon: ImageVector? = null,
    tint: Color = Coy.colors.text,
    leads: Boolean = true,
    mark: ImageVector = Icons.Right,
    enabled: Boolean = true,
    busy: Boolean = false,
    below: (@Composable () -> Unit)? = null,
    onClick: (() -> Unit)? = null,
) {
    // What stands below can say why it cannot be pressed, and stays as clear as it is.
    val seen = Modifier.alpha(if (enabled) 1f else NOT_NOW)
    val row = @Composable {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(start = 14.dp, end = 10.dp, top = 10.dp, bottom = 10.dp),
            Arrangement.spacedBy(10.dp),
            Alignment.CenterVertically,
        ) {
            if (icon != null) Glyph(icon, seen, size = 20.dp, tint = tint)
            Column(Modifier.weight(1f), Arrangement.spacedBy(1.dp)) {
                Text(title, seen, color = tint, style = Type.entry.breaking)
                Facts(facts(under, more), seen, color = Coy.colors.muted, style = Type.body.breaking)
                below?.invoke()
            }
            if (busy) {
                Box(Modifier.size(18.dp.withText()), Alignment.Center) { WorkingMark(size = 15.dp, color = Coy.colors.muted) }
            } else if (onClick != null && leads) {
                Glyph(mark, seen, size = 18.dp, tint = Coy.colors.muted)
            }
        }
    }
    when {
        onClick == null -> Box(modifier.fillMaxWidth().semantics(mergeDescendants = true) {}) { row() }
        enabled -> Pressable(onClick, modifier.fillMaxWidth()) { row() }
        else -> Box(modifier.fillMaxWidth().semantics(mergeDescendants = true) { disabled() }) { row() }
    }
}

/**
 * Something that is on or off. The whole line switches it. [busy]: it stands as the person wants it, and that is under way still. [below]: what
 * is to be read first under its name.
 */
@Composable
fun SwitchLine(
    title: String,
    under: String?,
    on: Boolean,
    onChange: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    busy: Boolean = false,
    below: (@Composable () -> Unit)? = null,
) {
    val colors = Coy.colors
    Row(
        modifier
            .fillMaxWidth()
            .toggleable(on, enabled, role = Role.Switch, onValueChange = onChange)
            .alpha(if (enabled) 1f else NOT_NOW)
            .heightIn(min = 56.dp)
            .padding(horizontal = 14.dp, vertical = 10.dp),
        Arrangement.spacedBy(14.dp),
    ) {
        Column(Modifier.weight(1f).align(Alignment.CenterVertically), Arrangement.spacedBy(2.dp)) {
            Text(title, style = Type.entry.breaking)
            // Before what can be long: at a large size of the text its end is not on the screen.
            below?.invoke()
            if (under != null) Text(under, color = colors.muted, style = Type.body.breaking)
        }
        OnOff(on, busy)
    }
}

/**
 * The switch itself, for a line that is pressed as a whole or in parts. [acts]: what is on also happens. Something that only stands on has none
 * of the colour of what runs.
 */
@Composable
internal fun OnOff(on: Boolean, busy: Boolean = false, acts: Boolean = true) {
    val colors = Coy.colors
    val track = if (acts) colors.fill else colors.muted.copy(alpha = 0.45f)
    Switch(
        on,
        onCheckedChange = null,
        // Within the switch, where it moves nothing that is read.
        thumbContent = if (busy) ({ WorkingMark(size = 12.dp, color = if (on) colors.fill else colors.sheet) }) else null,
        colors =
            SwitchDefaults.colors(
                checkedThumbColor = colors.onFill,
                checkedTrackColor = track,
                uncheckedThumbColor = colors.muted,
                uncheckedTrackColor = colors.plate,
                uncheckedBorderColor = colors.border,
            ),
    )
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
