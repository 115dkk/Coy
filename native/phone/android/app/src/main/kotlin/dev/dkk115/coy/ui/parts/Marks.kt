package dev.dkk115.coy.ui.parts

import android.os.SystemClock
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.LocalMotion
import kotlinx.coroutines.delay

/**
 * The mark of running work, the desktop's: eight spokes that light up one after the other, a turn in 0.92 s. It moves by steps and not with
 * every frame of the display, since it can run for as long as an agent works. It stands still when the person wants no motion.
 */
@Composable
fun WorkingMark(modifier: Modifier = Modifier, size: Dp = 16.dp, color: Color = Coy.colors.accent) {
    var step by remember { mutableIntStateOf(0) }
    if (LocalMotion.current) {
        LaunchedEffect(Unit) {
            while (true) {
                // All marks on a screen go by one clock, so that they turn together.
                step = ((SystemClock.uptimeMillis() / STEP_MS) % SPOKES).toInt()
                delay(STEP_MS - SystemClock.uptimeMillis() % STEP_MS)
            }
        }
    }
    Canvas(modifier.size(size.withText())) {
        val unit = this.size.minDimension / 24f
        repeat(SPOKES) { spoke ->
            val behind = (step - spoke + SPOKES) % SPOKES
            rotate(spoke * 360f / SPOKES) {
                drawLine(
                    color = color.copy(alpha = color.alpha * (1f - behind * 0.11f)),
                    start = Offset(center.x, center.y - 10f * unit),
                    end = Offset(center.x, center.y - 6f * unit),
                    strokeWidth = 2.2f * unit,
                    cap = StrokeCap.Round,
                )
            }
        }
    }
}

private const val SPOKES = 8
private const val STEP_MS = 115L

/** Where the app has the time from: a picture and a test stand still. */
val LocalClock = staticCompositionLocalOf<() -> Long> { System::currentTimeMillis }

/** The time, told again every [everyMs]. Only what reads it is drawn anew. */
@Composable
fun rememberNow(everyMs: Long = 1_000): Long {
    val clock = LocalClock.current
    var now by remember(clock) { mutableLongStateOf(clock()) }
    LaunchedEffect(clock, everyMs) {
        while (true) {
            now = clock()
            delay(everyMs - now % everyMs)
        }
    }
    return now
}

/** Coy's sign: a prompt that is still open. The same drawing as the app's icon. */
@Composable
fun CoyMark(modifier: Modifier = Modifier, color: Color = Coy.colors.accent) {
    Canvas(modifier) {
        val unit = size.minDimension / 24f
        val stroke = Stroke(width = 3.2f * unit, cap = StrokeCap.Round)
        drawArc(color, startAngle = 48f, sweepAngle = 264f, useCenter = false, Offset(4f * unit, 4f * unit), Size(16f * unit, 16f * unit), style = stroke)
        drawCircle(color, 2f * unit, Offset(17.6f * unit, 12f * unit))
    }
}
