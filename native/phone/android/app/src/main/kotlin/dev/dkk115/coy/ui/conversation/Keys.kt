package dev.dkk115.coy.ui.conversation

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imeAnimationSource
import androidx.compose.foundation.layout.imeAnimationTarget
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.State
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.FocusManager
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalWindowInfo
import dev.dkk115.coy.ui.theme.LocalMotion
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.first
import kotlin.math.max
import kotlin.math.roundToInt

/** Whether what is typed goes into a field, and whether it is to go there as soon as nothing lies over the screen any more. */
@Stable
class Keys {
    internal val place = FocusRequester()

    /** The field has them. */
    var here by mutableStateOf(false)
        internal set

    /** The field gets them, or gets them back, once the person can see it. */
    var due by mutableStateOf(false)
        private set

    fun want() {
        due = true
    }

    /** Something opens over the field, or the person goes elsewhere for it. */
    internal fun lend(focus: FocusManager) {
        if (!here) return
        due = true
        focus.clearFocus()
    }

    internal fun give() {
        due = false
        place.requestFocus()
    }

    /** The person turns to something else on the screen. What they have typed stays. */
    fun leave(focus: FocusManager) {
        due = false
        if (here) focus.clearFocus()
    }
}

internal fun Modifier.has(keys: Keys): Modifier = focusRequester(keys.place).onFocusChanged { keys.here = it.isFocused }

/** Gives [keys] back when nothing is over the field any more ([covered]), and takes them when the person has put the keyboard away. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun Follow(keys: Keys, covered: Boolean) {
    val focus = LocalFocusManager.current
    val window = LocalWindowInfo.current
    val density = LocalDensity.current
    val (now, next) = WindowInsets.ime to WindowInsets.imeAnimationTarget
    LaunchedEffect(covered) { if (covered) keys.lend(focus) }
    LaunchedEffect(covered, keys.due, window.isWindowFocused) { if (keys.due && !covered && window.isWindowFocused) keys.give() }
    LaunchedEffect(keys, density) {
        var was = false
        snapshotFlow { now.getBottom(density) > 0 || next.getBottom(density) > 0 }.collectLatest { up ->
            if (was && !up) {
                // Whoever changes from one keyboard to another has none for a moment.
                delay(GONE_MS)
                // Under another app's window it goes too, and is there again when that is closed.
                if (keys.here && window.isWindowFocused) focus.clearFocus()
            }
            was = up
        }
    }
    DisposableEffect(keys) {
        onDispose { keys.here = false }
    }
}

private const val GONE_MS = 500L

/** So long a keyboard may take to come before the field goes on without: one that floats and one of metal take no room. */
private const val COMES_MS = 260L
private const val MOVES_MS = 220
private val Out = CubicBezierEasing(0.2f, 0.8f, 0.2f, 1f)

/**
 * How far what stands under the text is unfolded, from 0 to 1: while the field has the [keys], and for as long as [held] says so. A keyboard
 * that comes or goes takes it along, so that both are one movement. Where none does it moves by itself.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun rememberUnfolding(keys: Keys, held: Boolean): State<Float> {
    val open = held || keys.here
    if (!LocalMotion.current) return rememberUpdatedState(if (open) 1f else 0f)
    val density = LocalDensity.current
    val (now, from, to) = Triple(WindowInsets.ime, WindowInsets.imeAnimationSource, WindowInsets.imeAnimationTarget)
    val board =
        remember(density) {
            derivedStateOf {
                val (before, after) = from.getBottom(density) to to.getBottom(density)
                when {
                    // It is there, and at most becomes higher or lower.
                    before > 0 && after > 0 -> 1f

                    before == 0 && after == 0 -> 0f

                    else -> (now.getBottom(density) / max(before, after).toFloat()).coerceIn(0f, 1f)
                }
            }
        }
    // The keyboard is there for this field, or was a moment ago.
    var mine by remember { mutableStateOf(false) }
    val own = remember { Animatable(if (open) 1f else 0f) }
    val part = remember(board) { derivedStateOf { if (mine) max(own.value, board.value) else own.value } }
    LaunchedEffect(held, keys.here, board) {
        val spec = tween<Float>(MOVES_MS, easing = Out)
        if (keys.here) mine = true
        if (held) {
            own.snapTo(part.value)
            own.animateTo(1f, spec)
            return@LaunchedEffect
        }
        if (mine && board.value == 1f) own.snapTo(0f)
        if (keys.here || board.value > 0f) delay(COMES_MS)
        if (keys.here) {
            if (board.value == 0f) own.animateTo(1f, spec)
            snapshotFlow { board.value }.first { it == 1f }
            own.snapTo(0f)
        } else {
            // It stays for another field.
            if (to.getBottom(density) > 0) {
                own.snapTo(part.value)
                mine = false
            }
            own.animateTo(0f, spec)
            snapshotFlow { board.value }.first { it == 0f }
            mine = false
        }
    }
    return part
}

/** Shows [content] as far as [part] of its height, from its top. What stands above it moves by as much, and nothing else does. */
@Composable
internal fun Unfolded(part: State<Float>, content: @Composable () -> Unit) {
    val there by remember(part) { derivedStateOf { part.value > 0f } }
    if (!there) return
    Layout(content, Modifier.clipToBounds().graphicsLayer { alpha = part.value }) { measurables, constraints ->
        val placed = measurables.map { it.measure(constraints.copy(minHeight = 0)) }
        val high = placed.maxOfOrNull { it.height } ?: 0
        layout(constraints.maxWidth, (high * part.value).roundToInt()) { placed.forEach { it.placeRelative(0, 0) } }
    }
}
