package dev.dkk115.coy.ui.reader

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.platform.LocalDensity
import kotlinx.coroutines.flow.first

/** Black and white can both be seen on it, and each as well as the other. */
private val UnderGlass = Color(0xFF767676)

/** A picture by itself, in the middle of the room there is. */
@Composable
internal fun PictureView(seen: Seen.Picture, name: String, onLarger: () -> Unit) {
    val zoom = remember(seen.drawn) { Zoom() }
    // What was sent may be turned as it was taken, which the original's own two sides do not say.
    val by = maxOf(seen.width, seen.height) / maxOf(seen.drawn.width, seen.drawn.height).toFloat()
    val own = with(LocalDensity.current) { Size(seen.drawn.width * by, seen.drawn.height * by) * density }
    LaunchedEffect(zoom) {
        snapshotFlow { zoom.isEnlarged && zoom.scale * zoom.fitted.width > seen.drawn.width }.first { it }
        onLarger()
    }
    val isNear by remember(zoom) { derivedStateOf { zoom.isEnlarged } }
    Zoomable(own, name, zoom = zoom) {
        // As it is fitted, the one that was made for this size looks better than one with more points.
        val drawn = seen.larger?.takeIf { isNear } ?: seen.drawn
        val isClear = drawn.still?.asAndroidBitmap()?.hasAlpha() ?: true
        DrawnView(drawn, Modifier.fillMaxSize().background(if (isClear) UnderGlass else Color.Transparent))
    }
}
