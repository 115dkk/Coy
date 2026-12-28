package dev.dkk115.coy.ui.parts

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.Text
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.LocalMotion
import dev.dkk115.coy.ui.theme.Type

/** Every button is at least this high, whatever the text. */
val TouchSize = 48.dp

/** How much is seen of what cannot be pressed now, beside what can. */
internal const val NOT_NOW = 0.55f

enum class Look { Filled, Tinted, Plain, Bare, Danger }

/** A button gives way a little under the finger. */
@Composable
internal fun Modifier.gives(source: MutableInteractionSource): Modifier {
    val pressed by source.collectIsPressedAsState()
    val moves = LocalMotion.current
    val scale by animateFloatAsState(if (pressed && moves) 0.97f else 1f, spring(stiffness = 900f), label = "press")
    return graphicsLayer {
        scaleX = scale
        scaleY = scale
    }
}

/** [beside]: a fact that belongs to the words, as a time. It stands apart from them, and goes into the next line whole. */
@Composable
fun Act(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    look: Look = Look.Plain,
    icon: ImageVector? = null,
    enabled: Boolean = true,
    beside: String? = null,
) {
    val colors = Coy.colors
    val source = remember { MutableInteractionSource() }
    val (plate, ink) =
        when (look) {
            Look.Filled -> colors.fill to colors.onFill
            Look.Tinted -> colors.accentPlate to colors.accent
            Look.Plain -> colors.plate to colors.text
            Look.Danger -> colors.dangerPlate to colors.danger
            Look.Bare -> Color.Transparent to colors.accent
        }
    Row(
        modifier
            .gives(source)
            .alpha(if (enabled) 1f else NOT_NOW)
            .clip(RoundedCornerShape(12.dp))
            .background(plate)
            .clickable(source, ripple(color = ink), enabled, role = Role.Button, onClick = onClick)
            .defaultMinSize(minHeight = TouchSize)
            .padding(horizontal = 16.dp, vertical = 10.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (icon != null) Glyph(icon, size = 18.dp, tint = ink)
        val words = if (beside == null) AnnotatedString(text) else apart(text, beside, Type.button)
        Text(words, color = ink, style = Type.button, textAlign = TextAlign.Center)
    }
}

/** A round button of an icon alone. [says] is what a screen reader calls it. */
@Composable
fun IconAct(
    icon: ImageVector,
    says: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    tint: Color = LocalContentColor.current,
    plate: Color = Color.Transparent,
    plateSize: Dp = 40.dp,
    iconSize: Dp = 22.dp,
) {
    val source = remember { MutableInteractionSource() }
    Box(
        modifier
            .size(TouchSize)
            .clip(CircleShape)
            .clickable(source, ripple(bounded = true, color = tint), enabled, role = Role.Button, onClick = onClick)
            .semantics { contentDescription = says },
        Alignment.Center,
    ) {
        Box(Modifier.gives(source).size(plateSize).clip(CircleShape).background(plate), Alignment.Center) {
            CompositionLocalProvider(LocalContentColor provides tint) { Glyph(icon, size = iconSize, tint = tint) }
        }
    }
}

/**
 * Buttons that stand for the choices of one question: beside each other and equally wide while the words of each fit on a line, else one
 * under the other. So no word is cut at any size of the text, and the thumb finds them where they were. Under each other the last comes
 * first, since it is what most people want; [ranked] is false for choices that are only a row of equals.
 */
@Composable
fun Choices(modifier: Modifier = Modifier, gap: Dp = 8.dp, ranked: Boolean = true, content: @Composable () -> Unit) {
    Layout(content, modifier) { measurables, constraints ->
        val space = gap.roundToPx()
        val width = constraints.maxWidth
        val share = (width - space * (measurables.size - 1)) / measurables.size.coerceAtLeast(1)
        val beside = measurables.all { it.maxIntrinsicWidth(Constraints.Infinity) <= share }
        val each = if (beside) share else width
        val high = measurables.maxOfOrNull { it.minIntrinsicHeight(each) } ?: 0
        val placed = measurables.map { it.measure(Constraints(each, each, if (beside) high else 0)) }
        val height = if (beside) placed.maxOfOrNull { it.height } ?: 0 else placed.sumOf { it.height } + space * (placed.size - 1).coerceAtLeast(0)
        layout(width, height) {
            var at = 0
            for (one in if (beside || !ranked) placed else placed.asReversed()) {
                if (beside) one.placeRelative(at, 0) else one.placeRelative(0, at)
                at += (if (beside) one.width else one.height) + space
            }
        }
    }
}

/** What a long press on something does besides the press itself. It has a name, for whoever cannot press long. */
@Immutable
data class Further(val name: String, val icon: ImageVector? = null, val act: () -> Unit)

/** Something larger than a button that can be pressed as a whole. */
@Composable
fun Pressable(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    shape: Shape = RectangleShape,
    plate: Color = Color.Transparent,
    says: String? = null,
    further: Further? = null,
    content: @Composable BoxScope.() -> Unit,
) {
    val source = remember { MutableInteractionSource() }
    Box(
        modifier
            .clip(shape)
            .background(plate)
            .combinedClickable(
                source,
                ripple(color = Coy.colors.text),
                onClickLabel = says,
                onLongClickLabel = further?.name,
                onLongClick = further?.act,
                onClick = onClick,
            ),
        content = content,
    )
}
