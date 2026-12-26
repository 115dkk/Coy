package dev.dkk115.coy.ui.parts

import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.graphics.Rect
import android.util.LruCache
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.LocalMotion
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException
import java.nio.ByteBuffer
import kotlin.math.max

/** Where a picture is. What is there does not change. */
sealed interface ShotAt {
    /** In a file of this app. */
    data class Here(val path: String) : ShotAt

    /** At the computer, which has made it small already. */
    data class There(val computer: String, val reference: String) : ShotAt
}

/** Pictures that are small enough to be shown by the dozen. [fetch]: asks a computer for one of its own. */
class Shots(private val reader: CoroutineDispatcher = Dispatchers.IO, private val fetch: suspend (ShotAt.There) -> ByteArray? = { null }) {
    private val read =
        object : LruCache<Pair<ShotAt, Int>, ImageBitmap>(MOST_BYTES) {
            override fun sizeOf(key: Pair<ShotAt, Int>, value: ImageBitmap) = value.width * value.height * 4
        }

    fun known(at: ShotAt, side: Int): ImageBitmap? = read[at to side]

    /** The middle of the picture as a square, turned as it was taken; null when it cannot be read. */
    suspend fun read(at: ShotAt, side: Int): ImageBitmap? {
        known(at, side)?.let { return it }
        val source =
            when (at) {
                is ShotAt.Here -> ImageDecoder.createSource(File(at.path))
                is ShotAt.There -> ImageDecoder.createSource(ByteBuffer.wrap(fetch(at) ?: return null))
            }
        return withContext(reader) {
            try {
                small(source, side).asImageBitmap().also { read.put(at to side, it) }
            } catch (_: IOException) {
                null
            }
        }
    }

    private fun small(source: ImageDecoder.Source, side: Int): Bitmap = ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
        val part = side / minOf(info.size.width, info.size.height).toFloat()
        val (wide, high) = listOf(info.size.width, info.size.height).map { max((it * part).toInt(), side) }
        decoder.setTargetSize(wide, high)
        // Of a long strip only this is ever in the memory.
        val (left, top) = (wide - side) / 2 to (high - side) / 2
        decoder.crop = Rect(left, top, left + side, top + side)
        decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
    }

    private companion object {
        /** Some dozens of them, or a few that stand alone. */
        const val MOST_BYTES = 12 shl 20
    }
}

/** A picture test has them read at once. */
val LocalShots = staticCompositionLocalOf { Shots() }

/** A picture as a square on a quiet plate. [at]: null while there is none to be shown; then [instead] stands on the plate. */
@Composable
fun Shot(at: ShotAt?, size: Dp, shape: Shape, modifier: Modifier = Modifier, instead: @Composable () -> Unit = {}) {
    val shots = LocalShots.current
    val side = with(LocalDensity.current) { size.roundToPx() }
    var picture by remember(at, side) { mutableStateOf(at?.let { shots.known(it, side) }) }
    // One that was known already is simply there.
    val came = remember(at, side) { picture == null }
    var none by remember(at, side) { mutableStateOf(false) }
    LaunchedEffect(at, side) {
        if (at == null || picture != null) return@LaunchedEffect
        picture = shots.read(at, side)
        none = picture == null
    }
    Box(modifier.size(size).clip(shape).background(Coy.colors.plate), Alignment.Center) {
        val shown = picture
        if (none) {
            Glyph(Icons.Picture, size = 24.dp, tint = Coy.colors.muted)
        } else if (at == null) {
            instead()
        }
        val seen by animateFloatAsState(if (shown == null) 0f else 1f, if (came && LocalMotion.current) tween(160) else snap(), label = "shot")
        if (shown != null) Image(shown, null, Modifier.fillMaxSize().graphicsLayer { alpha = seen }, contentScale = ContentScale.Crop)
    }
}
