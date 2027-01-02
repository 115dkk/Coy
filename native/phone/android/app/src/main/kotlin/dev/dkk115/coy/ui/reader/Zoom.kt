package dev.dkk115.coy.ui.reader

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.VectorConverter
import androidx.compose.animation.core.exponentialDecay
import androidx.compose.animation.core.tween
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculateCentroidSize
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.geometry.lerp
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.input.pointer.util.addPointerInputChange
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import androidx.compose.ui.util.lerp
import dev.dkk115.coy.ui.theme.LocalMotion
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlin.math.abs

/** How a picture stands in its room: 1 is fitted to it. All places are counted from the middle of the room. */
@Stable
internal class Zoom {
    var scale by mutableFloatStateOf(1f)
        private set

    /** Where the middle of the picture is. */
    var offset by mutableStateOf(Offset.Zero)
        private set
    private var room = Size.Zero

    /** The picture as it is fitted. */
    var fitted = Size.Zero
        private set
    var most = MOST
        private set

    val isEnlarged get() = scale > 1.01f
    private var going: Job? = null

    /** It moves by itself, until that is over or a finger comes down. */
    fun goes(scope: CoroutineScope, move: suspend Zoom.() -> Unit) {
        halt()
        going = scope.launch { move() }
    }

    fun halt() {
        going?.cancel()
    }

    /** [own]: the picture's own size, in points of the screen. It is never fitted to more than that. [edge]: what stays free around it then. */
    fun fit(room: Size, own: Size, edge: Float) {
        val part = minOf((room.width - 2 * edge) / own.width, (room.height - 2 * edge) / own.height, 1f).coerceAtLeast(0.001f)
        this.room = room
        fitted = Size(own.width * part, own.height * part)
        // Up to its own size, and a strip fills the room.
        most = maxOf(MOST, 1 / part, filling)
        set(scale, offset)
    }

    /** From here on it fills the room in both directions. */
    private val filling get() = maxOf(room.width / fitted.width, room.height / fitted.height)

    private fun limits(scale: Float) =
        Offset(((fitted.width * scale - room.width) / 2).coerceAtLeast(0f), ((fitted.height * scale - room.height) / 2).coerceAtLeast(0f))

    private fun set(scale: Float, offset: Offset) {
        this.scale = scale.coerceIn(1f, most)
        val (x, y) = limits(this.scale)
        this.offset = Offset(offset.x.coerceIn(-x, x), offset.y.coerceIn(-y, y))
    }

    /** Where the middle has to be for a [scale] at which the point under [about] stays there. */
    private fun around(about: Offset, scale: Float) = about - (about - offset) * (scale / this.scale)

    fun move(by: Offset, zoom: Float, about: Offset) {
        val next = (scale * zoom).coerceIn(1f, most)
        set(next, around(about, next) + by)
    }

    /** Whether the finger can push it to there. Else the movement is somebody else's: that of the page to the next one. */
    fun takes(pan: Offset): Boolean {
        val (x, y) = limits(scale)
        return if (abs(pan.x) > abs(pan.y)) (if (pan.x > 0) offset.x < x else offset.x > -x) else y > 0
    }

    /** Enlarged about a point, or fitted again. */
    suspend fun turn(about: Offset, moves: Boolean) {
        val to = if (isEnlarged) 1f else maxOf(DOUBLE, filling).coerceAtMost(most)
        go(to, if (isEnlarged) Offset.Zero else around(about, to), moves)
    }

    /** As [wide] as that, and with [part] of the picture, from 0 to 1 in both directions, in the middle. */
    suspend fun enter(part: Offset, wide: Float, moves: Boolean) {
        val to = (wide / fitted.width).coerceIn(1f, most)
        go(to, Offset((0.5f - part.x) * fitted.width, (0.5f - part.y) * fitted.height) * to, moves)
    }

    private suspend fun go(scale: Float, offset: Offset, moves: Boolean) {
        val (from, at) = this.scale to this.offset
        if (!moves) return set(scale, offset)
        Animatable(0f).animateTo(1f, tween(240, easing = Out)) { set(lerp(from, scale, value), lerp(at, offset, value)) }
    }

    /** It slides on after the finger has left it. */
    suspend fun glide(speed: Velocity) {
        val (x, y) = limits(scale)
        val at = Animatable(offset, Offset.VectorConverter).apply { updateBounds(Offset(-x, -y), Offset(x, y)) }
        at.animateDecay(Offset(speed.x, speed.y), exponentialDecay(frictionMultiplier = 2f)) { set(scale, value) }
    }

    private companion object {
        const val MOST = 5f
        const val DOUBLE = 2.5f
        val Out = CubicBezierEasing(0.2f, 0.8f, 0.2f, 1f)
    }
}

/**
 * A picture of the size [own], in points of the screen, in the middle of its room: two fingers enlarge it, one moves it, and a double press does
 * both. [begins]: where it was pressed to come here, as a part of it from 0 to 1, and how wide it is to be seen. [says]: what a screen reader
 * calls it.
 */
@Composable
internal fun Zoomable(
    own: Size,
    says: String,
    modifier: Modifier = Modifier,
    zoom: Zoom = remember { Zoom() },
    begins: Pair<Offset, Float>? = null,
    edge: Dp = 0.dp,
    content: @Composable () -> Unit,
) {
    val moves = LocalMotion.current
    val scope = rememberCoroutineScope()
    BoxWithConstraints(modifier.fillMaxSize().clipToBounds(), Alignment.Center) {
        val room = Size(constraints.maxWidth.toFloat(), constraints.maxHeight.toFloat())
        val free = with(LocalDensity.current) { edge.toPx() }
        remember(zoom, room, own, free) { zoom.fit(room, own, free) }
        LaunchedEffect(zoom) { begins?.let { (part, wide) -> zoom.enter(part, wide, moves) } }
        Box(
            Modifier
                .fillMaxSize()
                .pointerInput(zoom) { detectTapGestures(onDoubleTap = { at -> zoom.goes(scope) { turn(at - middle, moves) } }) }
                // A detector of its own: beside the other one within a single input it kept the double press from it.
                .pointerInput(zoom) { follow(zoom) { speed -> zoom.goes(scope) { glide(speed) } } }
                .semantics {
                    contentDescription = says
                    role = Role.Image
                },
            Alignment.Center,
        ) {
            val size = with(LocalDensity.current) { zoom.fitted.toDpSize() }
            Box(
                Modifier.size(size).graphicsLayer {
                    scaleX = zoom.scale
                    scaleY = zoom.scale
                    translationX = zoom.offset.x
                    translationY = zoom.offset.y
                },
            ) { content() }
        }
    }
}

private val PointerInputScope.middle get() = Offset(size.width / 2f, size.height / 2f)

/** What the fingers do to it. What it does not take is left to whoever is around it. */
private suspend fun PointerInputScope.follow(zoom: Zoom, slide: (Velocity) -> Unit) = awaitEachGesture {
    awaitFirstDown(requireUnconsumed = false)
    zoom.halt()
    val speed = VelocityTracker()
    val slop = viewConfiguration.touchSlop
    var begun = false
    var moved = Offset.Zero
    var grown = 1f
    while (true) {
        val event = awaitPointerEvent()
        if (event.changes.none { it.pressed }) break
        // The pages around it move under this finger already.
        if (!begun && event.changes.any { it.isConsumed }) return@awaitEachGesture
        val by = event.calculateZoom()
        val pan = event.calculatePan()
        val several = event.changes.count { it.pressed } > 1
        if (!begun) {
            grown *= by
            moved += pan
            if (several) {
                begun = abs(1 - grown) * event.calculateCentroidSize(useCurrent = false) > slop || moved.getDistance() > slop
            } else if (moved.getDistance() > slop) {
                if (!zoom.takes(moved)) return@awaitEachGesture
                begun = true
            }
        }
        if (!begun) continue
        if (several) speed.resetTracking() else event.changes.firstOrNull { it.pressed }?.let(speed::addPointerInputChange)
        if (by != 1f || pan != Offset.Zero) zoom.move(pan, by, event.calculateCentroid(useCurrent = false) - middle)
        event.changes.forEach { if (it.positionChanged()) it.consume() }
    }
    if (begun) slide(speed.calculateVelocity())
}
