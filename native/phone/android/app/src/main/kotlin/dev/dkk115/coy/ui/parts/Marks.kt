package dev.dkk115.coy.ui.parts

import android.os.SystemClock
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.IntState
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
    val step by rememberTurn()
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

/** At which of its [SPOKES] a mark is on its way round. Only what draws it is drawn anew. */
@Composable
private fun rememberTurn(): IntState {
    val step = remember { mutableIntStateOf(0) }
    if (LocalMotion.current) {
        LaunchedEffect(Unit) {
            while (true) {
                // All marks on a screen go by one clock, so that they turn together.
                step.intValue = ((SystemClock.uptimeMillis() / STEP_MS) % SPOKES).toInt()
                delay(STEP_MS - SystemClock.uptimeMillis() % STEP_MS)
            }
        }
    }
    return step
}

/**
 * A ring that fills with the steps that are done, the desktop's (`step_ring.rs`). [part]: from 0 to 1. While somebody is at them ([moves]) a
 * light goes round what is left, by the clock of [WorkingMark]; it is not there when the person wants no motion.
 */
@Composable
fun StepRing(part: Float, modifier: Modifier = Modifier, size: Dp = 16.dp, color: Color = Coy.colors.accent, moves: Boolean = false) {
    val turn = if (moves && LocalMotion.current) rememberTurn() else null
    Canvas(modifier.size(size.withText())) {
        val wide = this.size.minDimension * 0.15f
        val at = Offset(wide / 2, wide / 2)
        val round = Size(this.size.width - wide, this.size.height - wide)

        // From the top, as a clock goes.
        fun arc(from: Float, to: Float, ink: Color) = drawArc(ink, 360 * from - 90, 360 * (to - from), useCenter = false, at, round, style = Stroke(wide))
        if (part < 1) arc(part, 1f, color.copy(alpha = color.alpha * GROUND))
        turn?.let { lightOf(part, it.intValue.toFloat() / SPOKES) }?.forEach { (from, to, bright) ->
            arc(from, to, color.copy(alpha = color.alpha * bright * BRIGHTEST))
        }
        if (part > 0) arc(0f, part, color)
    }
}

/** How much of its ink the ring has where nothing is done yet, and how much the light adds at its head: it never looks like what is done. */
private const val GROUND = 0.2f
private const val BRIGHTEST = 0.4f

/** The light and its tail, as a part of the ring, in pieces that grow brighter towards its head. */
private const val LIGHT = 0.25f
private const val PIECES = 6

/** The pieces of the light that lie on what is left of the ring: from, to, and how bright. [head]: where it is on its way round. */
internal fun lightOf(part: Float, head: Float): List<Triple<Float, Float, Float>> {
    val piece = LIGHT / PIECES
    return (0 until PIECES)
        .flatMap { at ->
            val from = head - LIGHT + piece * at
            // What lies before the top of the ring is at its end.
            listOf(from, from + 1).map { Triple(it.coerceAtLeast(part), (it + piece).coerceAtMost(1f), (at + 1f) / PIECES) }
        }.filter { (from, to, _) -> to > from }
}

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
