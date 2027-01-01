package dev.dkk115.coy.ui.parts

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.indication
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text

/** Something that is chosen already and can be chosen otherwise. */
@Composable
internal fun Chip(icon: ImageVector, name: String, says: String, onClick: () -> Unit) {
    val colors = Coy.colors
    val shape = RoundedCornerShape(12.dp)
    // Heard alone, the name does not say what is chosen here.
    Pressable(onClick, Modifier.border(1.dp, colors.border, shape).semantics { contentDescription = "$says, $name" }, shape) {
        Row(Modifier.heightIn(min = TouchSize).padding(start = 12.dp, end = 8.dp), Arrangement.spacedBy(7.dp), Alignment.CenterVertically) {
            Glyph(icon, size = 18.dp, tint = colors.muted)
            Text(name, Modifier.widthIn(max = 200.dp.withText()).weight(1f, fill = false), style = Type.button, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Glyph(Icons.Unfold, size = 16.dp, tint = colors.muted)
        }
    }
}

/** The same within the frame of a field, where the words of the person come first. The finger has as much room. */
@Composable
internal fun SmallChip(icon: ImageVector, name: String, says: String, modifier: Modifier = Modifier, after: String? = null, onClick: () -> Unit) =
    SmallChip(name, says, modifier, { Glyph(icon, size = 16.dp, tint = Coy.colors.muted) }, onClick, after = after)

/**
 * [mark]: what stands before the name. [choice]: one of several is chosen there, and not only something looked at. [after]: what belongs to the
 * name, and stays whole where that is cut. [short]: the mark stands alone, where there is no room for the name.
 */
@Composable
internal fun SmallChip(
    name: String,
    says: String,
    modifier: Modifier,
    mark: @Composable () -> Unit,
    onClick: () -> Unit,
    choice: Boolean = true,
    after: String? = null,
    short: Boolean = false,
) {
    val colors = Coy.colors
    val source = remember { MutableInteractionSource() }
    Box(
        modifier
            .clickable(source, indication = null, role = Role.Button, onClick = onClick)
            .heightIn(min = TouchSize)
            .semantics { contentDescription = listOfNotNull(says, name, after).joinToString(", ") },
        Alignment.Center,
    ) {
        Row(
            Modifier
                .clip(CircleShape)
                .background(colors.plate)
                .indication(source, ripple(color = colors.text))
                .heightIn(min = 34.dp)
                .padding(
                    start = 11.dp,
                    end =
                        if (choice) {
                            9.dp
                        } else if (short) {
                            11.dp
                        } else {
                            12.dp
                        },
                    top = 6.dp,
                    bottom = 6.dp,
                ),
            Arrangement.spacedBy(6.dp),
            Alignment.CenterVertically,
        ) {
            mark()
            if (!short) Text(name, Modifier.weight(1f, fill = false), style = Type.label, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (after != null) Text(after, color = colors.muted, style = Type.label, maxLines = 1)
            if (choice) Glyph(Icons.Unfold, size = 14.dp, tint = colors.muted)
        }
    }
}

/**
 * A page of a sheet on which one of several is chosen. [onBack]: to the page before; null where it is the only one. [above]: what stands
 * still over them.
 */
@Composable
internal fun Choosing(
    title: String,
    onBack: (() -> Unit)? = null,
    modifier: Modifier = Modifier,
    list: LazyListState = rememberLazyListState(),
    above: (@Composable () -> Unit)? = null,
    entries: LazyListScope.() -> Unit,
) {
    Column(modifier.fillMaxWidth()) {
        if (onBack == null) {
            Text(
                title,
                Modifier.padding(start = Edge, end = Edge, top = 18.dp, bottom = 6.dp).semantics { heading() },
                style = Type.title,
            )
        } else {
            Row(Modifier.fillMaxWidth().padding(start = 6.dp, end = Edge, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                IconAct(Icons.Back, text(R.string.back), onBack)
                Text(title, Modifier.weight(1f).semantics { heading() }, style = Type.title)
            }
        }
        above?.invoke()
        LazyColumn(Modifier.fillMaxWidth().padding(horizontal = 8.dp).padding(bottom = 12.dp), list, content = entries)
    }
}

/** One of them. [path]: tells two of one name apart. */
@Composable
internal fun Choice(icon: ImageVector, name: String, path: String?, chosen: Boolean, under: (@Composable () -> Unit)? = null, onClick: () -> Unit) {
    val colors = Coy.colors
    Pressable(
        onClick,
        Modifier.fillMaxWidth().semantics {
            role = Role.RadioButton
            selected = chosen
        },
        RoundedCornerShape(12.dp),
    ) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 12.dp, vertical = 8.dp),
            Arrangement.spacedBy(12.dp),
            Alignment.CenterVertically,
        ) {
            Glyph(icon, tint = colors.muted)
            Column(Modifier.weight(1f)) {
                Text(name, style = Type.entry, maxLines = if (largeText) 2 else 1, overflow = TextOverflow.Ellipsis)
                // The end of a path tells two folders of one name apart.
                if (path != null) Text(path, color = colors.muted, style = Type.code, maxLines = 1, overflow = TextOverflow.StartEllipsis)
                under?.invoke()
            }
            if (chosen) Glyph(Icons.Check, tint = colors.accent)
        }
    }
}

/** One of several of which one holds, in words alone. [more]: another fact beside [why]. [beside]: how far they stand from its edges. */
@Composable
internal fun Option(
    title: String,
    why: String?,
    chosen: Boolean,
    modifier: Modifier = Modifier,
    beside: Dp = 14.dp,
    more: String? = null,
    onChoose: () -> Unit,
) {
    Row(
        modifier
            .fillMaxWidth()
            .selectable(chosen, role = Role.RadioButton, onClick = onChoose)
            .heightIn(min = 56.dp)
            .padding(horizontal = beside, vertical = 10.dp),
        Arrangement.spacedBy(14.dp),
        Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Text(title, style = Type.entry.breaking)
            Facts(facts(why, more), color = Coy.colors.muted, style = Type.body.breaking)
        }
        Glyph(Icons.Check, Modifier.alpha(if (chosen) 1f else 0f), tint = Coy.colors.accent)
    }
}

/** One of a few of which each is a word or two, beside each other on one plate. [chosen]: its place; null, or less than 0, where none is yet. */
@Composable
internal fun FewChoices(names: List<String>, chosen: Int?, modifier: Modifier = Modifier, enabled: Boolean = true, onChoose: (Int) -> Unit) {
    val colors = Coy.colors
    val seen = modifier.fillMaxWidth().alpha(if (enabled) 1f else NOT_NOW)
    Box(seen.clip(RoundedCornerShape(14.dp)).background(colors.plate).padding(4.dp)) {
        Choices(gap = 4.dp, ranked = false) {
            names.forEachIndexed { place, name ->
                val holds = place == chosen
                val plate =
                    if (!holds) {
                        Color.Transparent
                    } else if (colors.dark) {
                        colors.layer3
                    } else {
                        colors.base
                    }
                Box(
                    Modifier
                        .clip(InnerShape)
                        .background(plate)
                        .selectable(holds, enabled, role = Role.RadioButton) { onChoose(place) }
                        .heightIn(min = TouchSize - 4.dp)
                        .padding(horizontal = 8.dp, vertical = 8.dp),
                    Alignment.Center,
                ) { Text(name, color = if (holds) colors.text else colors.muted, style = Type.button, textAlign = TextAlign.Center) }
            }
        }
    }
}
