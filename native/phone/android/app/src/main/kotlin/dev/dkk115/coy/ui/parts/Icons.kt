package dev.dkk115.coy.ui.parts

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.Hyphens
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/** Coy's icons: lines of one weight on a grid of 24, drawn for this app. */
object Icons {
    private const val CIRCLE = "M12 4a8 8 0 1 0 0 16a8 8 0 0 0 0-16z"

    val Back = lines("M19 12H5M11 6l-6 6l6 6")
    val Up = lines("M12 19V5.5M6 11.5l6-6l6 6", 2f)
    val Down = lines("M12 5v13.500M6 12.5l6 6l6-6", 2f)
    val Right = lines("M9.500 6.500l5.500 5.500l-5.500 5.500")
    val Unfold = lines("M6.500 9.500l5.500 5.500l5.500-5.500")
    val Check = lines("M5 12.800l4.500 4.500L19 7.500")
    val Close = lines("M6.500 6.500l11 11M17.500 6.500l-11 11")
    val Copy =
        lines(
            "M10 9h8.500a1.500 1.500 0 0 1 1.500 1.500v8a1.500 1.500 0 0 1-1.500 1.500h-8.500a1.500 1.500 0 0 1-1.500-1.500v-8a1.500 1.500 0 0 1 1.500-1.500z" +
                "M15.500 6v-.500a1.500 1.500 0 0 0-1.500-1.500h-8.500a1.500 1.500 0 0 0-1.500 1.500v8a1.500 1.500 0 0 0 1.500 1.500",
        )
    val Folder =
        lines(
            "M4 7.500a1.500 1.500 0 0 1 1.500-1.500h3.700l2.100 2.400h7.200a1.500 1.500 0 0 1 1.500 1.500v7.100a1.500 1.500 0 0 1-1.500 1.500h-13a1.500 1.500 0 0 1-1.500-1.500z",
        )

    /** A pane at the left that is folded away. */
    val Places =
        lines(
            "M5.500 5h13a1.500 1.500 0 0 1 1.500 1.500v11a1.500 1.500 0 0 1-1.500 1.500h-13a1.500 1.500 0 0 1-1.500-1.500v-11a1.500 1.500 0 0 1 1.500-1.500zM9.500 5v14",
        )
    val Home = lines("M4.500 11.500l7.500-6.500l7.500 6.500M6.500 10v8a1 1 0 0 0 1 1h9a1 1 0 0 0 1-1v-8")
    val Drive =
        lines("M6.800 6h10.400l2.800 6.500v4a1.500 1.500 0 0 1-1.500 1.500h-13a1.500 1.500 0 0 1-1.500-1.500v-4zM4 12.500h16M16.500 15.300h.010")
    val Computer =
        lines(
            "M5.500 5h13a1.500 1.500 0 0 1 1.500 1.500v8a1.500 1.500 0 0 1-1.500 1.500h-13a1.500 1.500 0 0 1-1.500-1.500v-8a1.500 1.500 0 0 1 1.500-1.500zM12 16v3.500M8.500 19.500h7",
        )
    val Phone =
        lines(
            "M8.500 4h7a1.500 1.500 0 0 1 1.500 1.500v13a1.500 1.500 0 0 1-1.500 1.500h-7a1.500 1.500 0 0 1-1.500-1.500v-13a1.500 1.500 0 0 1 1.500-1.500zM11 17h2",
        )
    val Again = lines("M19 5v4.500h-4.500M18.600 9.500a7 7 0 1 0 .400 3.500")
    val Terminal = lines("M5.500 7.500l4.500 4.500l-4.500 4.500M12.500 17h6")
    val Eye =
        lines(
            "M3.500 12c1.900-3.700 4.900-5.500 8.500-5.500s6.600 1.800 8.500 5.500c-1.900 3.700-4.900 5.500-8.500 5.500S5.400 15.700 3.500 12z" +
                "M12 9.500a2.500 2.500 0 1 0 0 5a2.500 2.500 0 0 0 0-5z",
        )
    val EyeOff =
        lines(
            "M9 6.900a9.500 9.500 0 0 1 3-.400c3.600 0 6.600 1.800 8.500 5.500a12 12 0 0 1-2.300 3.100" +
                "M15 17a9.500 9.500 0 0 1-3 .500c-3.600 0-6.600-1.800-8.500-5.500a12 12 0 0 1 2.500-3.300" +
                "M10.300 10.200a2.500 2.500 0 0 0 3.500 3.500M5 5l14 14",
        )
    val Camera =
        lines(
            "M4.500 8h3l1.500-2.500h6L16.500 8h3a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1h-15a1 1 0 0 1-1-1V9a1 1 0 0 1 1-1zM12 10.100a3.200 3.200 0 1 0 0 6.400a3.200 3.200 0 0 0 0-6.400z",
        )
    val Picture =
        lines(
            "M6 5h12a1.500 1.500 0 0 1 1.500 1.500v11a1.500 1.500 0 0 1-1.500 1.500h-12a1.500 1.500 0 0 1-1.500-1.500v-11a1.500 1.500 0 0 1 1.500-1.500z" +
                "M4.500 16l4.200-4.200a1.300 1.300 0 0 1 1.800 0l6.800 6.800M14 15l1.700-1.700a1.300 1.300 0 0 1 1.800 0l2 2M15 9.300h.010",
        )
    val Lock =
        lines(
            "M7 11h10a1.500 1.500 0 0 1 1.500 1.500v6a1.500 1.500 0 0 1-1.500 1.500H7a1.500 1.500 0 0 1-1.500-1.500v-6A1.500 1.500 0 0 1 7 11zM8.500 11V8.500a3.500 3.500 0 0 1 7 0V11",
        )
    val Plus = lines("M12 5.500v13M5.500 12h13")
    val Minus = lines("M6.500 12h11")
    val Pencil = lines("M5 19l1-4L15.900 5.100a1.600 1.600 0 0 1 2.300 0l.700.700a1.600 1.600 0 0 1 0 2.300L9 18z")
    val Globe = lines("${CIRCLE}M4 12h16M12 4c2.200 2.300 3.200 5 3.200 8s-1 5.700-3.200 8c-2.200-2.300-3.200-5-3.200-8s1-5.700 3.200-8z")
    val Plug = lines("M9 4v4M15 4v4M7 8h10v3.500a5 5 0 0 1-10 0zM12 16.500v3.500")
    val Question = lines("${CIRCLE}M9.700 9.800a2.350 2.350 0 1 1 3.500 2c-.800.450-1.200.900-1.200 1.700M12 16.300h.010")
    val Alert =
        lines(
            "M10.900 5.300a1.250 1.250 0 0 1 2.200 0l6.500 11.800a1.250 1.250 0 0 1-1.100 1.900h-13a1.250 1.250 0 0 1-1.100-1.900zM12 10v3.800M12 16.300h.010",
        )
    val Stopped = lines("${CIRCLE}M9.600 9.600l4.800 4.800M14.400 9.600l-4.800 4.800")
    val Clock = lines("${CIRCLE}M12 8v4.300l2.700 1.700")
    val Sliders =
        lines(
            "M4.500 8h7.500M18 8h1.500M4.500 16h1.500M12 16h7.500M15 5.900a2.100 2.100 0 1 0 0 4.200a2.100 2.100 0 0 0 0-4.200zM9 13.900a2.100 2.100 0 1 0 0 4.200a2.100 2.100 0 0 0 0-4.200z",
        )
    val Agent =
        lines(
            "M7.500 8h9a1.500 1.500 0 0 1 1.500 1.500v7a1.500 1.500 0 0 1-1.500 1.500h-9a1.500 1.500 0 0 1-1.500-1.500v-7a1.500 1.500 0 0 1 1.500-1.500zM12 8v-3M9.700 12.300v1.400M14.300 12.300v1.400",
        )
    val Model = lines("M8 8h8v8H8zM10 5v3M14 5v3M10 16v3M14 16v3M5 10h3M5 14h3M16 10h3M16 14h3")

    /** One that has three work for it. */
    val Agents =
        lines(
            "M12 4a2 2 0 1 0 0 4a2 2 0 0 0 0-4zM12 8v8M6 16v-1.500a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v1.500" +
                "M6 16a2 2 0 1 0 0 4a2 2 0 0 0 0-4zM12 16a2 2 0 1 0 0 4a2 2 0 0 0 0-4zM18 16a2 2 0 1 0 0 4a2 2 0 0 0 0-4z",
        )
    val Archive = lines("M4.500 5.500h15v3.500h-15zM6 9v8.500a1.500 1.500 0 0 0 1.500 1.500h9a1.500 1.500 0 0 0 1.500-1.500V9M10 12.500h4")
    val Thought = lines("M6.500 12h.010M12 12h.010M17.500 12h.010", 2.6f)
    val File = lines("M13.500 4h-6a1.500 1.500 0 0 0-1.500 1.500v13a1.500 1.500 0 0 0 1.500 1.500h9a1.500 1.500 0 0 0 1.500-1.500v-10zM13.500 4v4.500h4.500")

    val Talk =
        lines(
            "M5.500 5h13a1.500 1.500 0 0 1 1.500 1.500v8.500a1.500 1.500 0 0 1-1.500 1.500h-7l-4 3.500v-3.500h-2a1.500 1.500 0 0 1-1.500-1.500v-8.500a1.500 1.500 0 0 1 1.500-1.500z",
        )

    /** The chat beside a conversation. */
    val Side =
        lines(
            "M5.500 4.500h8a1.500 1.500 0 0 1 1.500 1.500v4.500a1.500 1.500 0 0 1-1.500 1.500h-4l-3 2.500v-2.500h-1" +
                "a1.500 1.500 0 0 1-1.500-1.500v-4.500a1.500 1.500 0 0 1 1.500-1.500z" +
                "M18 9.500h.500a1.500 1.500 0 0 1 1.500 1.500v5a1.500 1.500 0 0 1-1.500 1.500h-1v2.500l-3-2.500h-4a1.500 1.500 0 0 1-1.500-1.500v-1",
        )

    /** Text goes to where the cursor is. */
    val Put = lines("M4.500 12h9.500M10.200 8.200l3.800 3.800l-3.800 3.800M18.500 6v12")
    val Clear =
        lines(
            "M12.800 5.700a1.500 1.500 0 0 1 2.100 0l3.900 3.900a1.500 1.500 0 0 1 0 2.100l-7.300 7.300h-3.500l-3-3a1.500 1.500 0 0 1 0-2.100zM8.900 9.600l6 6M11.500 19h8",
        )
    val Download = lines("M12 4.500v10M8 10.700l4 4l4-4M5.500 16v2a1.500 1.500 0 0 0 1.500 1.500h10a1.500 1.500 0 0 0 1.500-1.500v-2")
    val Upload = lines("M12 14.500v-10M8 8.300l4-4l4 4M5.500 16v2a1.500 1.500 0 0 0 1.500 1.500h10a1.500 1.500 0 0 0 1.500-1.500v-2")
    val Pause = lines("M9 6.500v11M15 6.500v11", 2.2f)
    val Play = lines("M8.500 6.300l9 5.700l-9 5.700z")
    val Share =
        lines(
            "M16.500 4.400a2.200 2.200 0 1 0 0 4.400a2.200 2.200 0 0 0 0-4.400zM7 9.800a2.200 2.200 0 1 0 0 4.400a2.200 2.200 0 0 0 0-4.400zM16.500 15.200a2.200 2.200 0 1 0 0 4.400a2.200 2.200 0 0 0 0-4.400zM9 10.900l5.500-3.100M9 13.100l5.500 3.100",
        )
    val Search = lines("M10.800 5.300a5.500 5.500 0 1 0 0 11a5.500 5.500 0 0 0 0-11zM14.900 14.900l4.300 4.300")
    val Changes =
        lines(
            "M13.500 4h-6a1.500 1.500 0 0 0-1.500 1.500v13a1.500 1.500 0 0 0 1.500 1.500h9a1.500 1.500 0 0 0 1.500-1.500v-10zM12 9v5M9.500 11.500h5M9.500 17h5",
        )
    val Branch =
        lines(
            "M7 8.500a2 2 0 1 0 0-4a2 2 0 0 0 0 4zM17 8.500a2 2 0 1 0 0-4a2 2 0 0 0 0 4zM12 19.500a2 2 0 1 0 0-4a2 2 0 0 0 0 4zM7 8.500v1.500a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2v-1.500M12 12v3.500",
        )
    val Goal = lines("${CIRCLE}M12 8.500a3.500 3.500 0 1 0 0 7a3.500 3.500 0 0 0 0-7zM12 12h.010")
    val Undo = lines("M8.500 6l-3.500 3.500l3.500 3.500M5 9.500h9.500a4.500 4.500 0 0 1 0 9h-4")
    val Skill = lines("M5 5.500h5.500v5.500H5zM5 14h5.500v5.500H5zM13.500 14h5.500v5.500h-5.500zM16.250 4.700l3.600 3.550l-3.600 3.550l-3.600-3.550z")
    val Pen = lines("M5 19l1-4l9.700-9.700a1.500 1.500 0 0 1 2.100 0l.900.900a1.500 1.500 0 0 1 0 2.100L9 18zM14 7l3 3")
    val Unarchive =
        lines(
            "M4.500 5.500h15v3.500h-15zM6 9v8.500a1.500 1.500 0 0 0 1.500 1.500h9a1.500 1.500 0 0 0 1.500-1.500V9M12 16.500v-5M9.800 13.500l2.200-2.200l2.200 2.200",
        )
    val More = lines("M12 6.500h.010M12 12h.010M12 17.500h.010", 2.8f)

    /** Squares and boxes are drawn full: stop, and the mark of a state. */
    val Stop =
        shape("M8.500 7h7a1.500 1.500 0 0 1 1.500 1.500v7a1.500 1.500 0 0 1-1.500 1.500h-7a1.500 1.500 0 0 1-1.500-1.500v-7a1.500 1.500 0 0 1 1.500-1.500z")

    private fun lines(path: String, weight: Float = 1.7f): ImageVector = ImageVector
        .Builder(defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f)
        .addPath(
            pathData = addPathNodes(path),
            stroke = SolidColor(Color.Black),
            strokeLineWidth = weight,
            strokeLineCap = StrokeCap.Round,
            strokeLineJoin = StrokeJoin.Round,
        ).build()

    private fun shape(path: String): ImageVector = ImageVector
        .Builder(defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f)
        .addPath(pathData = addPathNodes(path), fill = SolidColor(Color.Black))
        .build()
}

/** Something drawn beside a text grows with it, though not as far: at twice the size of the text it would take the text's room. */
@Composable
@ReadOnlyComposable
fun Dp.withText(): Dp = this * LocalDensity.current.fontScale.coerceIn(1f, 1.45f)

/** An icon beside words that say the same: a screen reader passes it over. */
@Composable
fun Glyph(icon: ImageVector, modifier: Modifier = Modifier, size: Dp = 20.dp, tint: Color = LocalContentColor.current) {
    Icon(icon, contentDescription = null, modifier = modifier.size(size.withText()), tint = tint)
}

/** Holds a mark at the height of the first line of the text beside it, whatever its size. */
@Composable
fun BesideLine(style: TextStyle, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    Box(modifier.height(with(LocalDensity.current) { style.lineHeight.toDp() }), Alignment.Center) { content() }
}

/**
 * With words broken at their syllables where the text is large: a long one does not fit on a line then, and would be cut anywhere. Text of the
 * usual size is left whole.
 */
val TextStyle.breaking: TextStyle
    @Composable @ReadOnlyComposable
    get() = if (largeText) copy(hyphens = Hyphens.Auto) else this

/** The text is so large that what stood beside each other has to stand under each other. */
val largeText: Boolean
    @Composable @ReadOnlyComposable
    get() = LocalDensity.current.fontScale >= 1.4f
