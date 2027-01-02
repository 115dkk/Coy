package dev.dkk115.coy.ui.reader

import android.graphics.ImageDecoder
import android.graphics.drawable.AnimatedImageDrawable
import android.graphics.drawable.BitmapDrawable
import android.graphics.drawable.Drawable
import android.os.Handler
import android.os.Looper
import androidx.compose.foundation.Image
import androidx.compose.runtime.Composable
import androidx.compose.runtime.RememberObserver
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.layout.ContentScale
import dev.dkk115.coy.ui.theme.LocalMotion
import java.io.IOException
import java.nio.ByteBuffer
import kotlin.math.roundToInt

/** No side of a picture is larger in the memory, whatever the file has. */
internal const val LONGEST_SIDE = 4_096

/** A picture that is ready to be drawn: one that stands still, or one that plays. */
@Stable
class Drawn private constructor(internal val still: ImageBitmap?, internal val moving: AnimatedImageDrawable?, val width: Int, val height: Int) {
    constructor(still: ImageBitmap) : this(still, null, still.width, still.height)

    internal constructor(moving: AnimatedImageDrawable) : this(null, moving, moving.intrinsicWidth, moving.intrinsicHeight)
}

/** Null for bytes that the phone cannot draw. */
internal fun drawn(bytes: ByteArray): Drawn? = try {
    val drawable =
        ImageDecoder.decodeDrawable(ImageDecoder.createSource(ByteBuffer.wrap(bytes))) { decoder, info, _ ->
            val longest = maxOf(info.size.width, info.size.height)
            if (longest > LONGEST_SIDE) {
                fun fit(side: Int) = (side.toLong() * LONGEST_SIDE / longest).toInt().coerceAtLeast(1)
                decoder.setTargetSize(fit(info.size.width), fit(info.size.height))
            }
        }
    when (drawable) {
        is AnimatedImageDrawable -> Drawn(drawable)
        is BitmapDrawable -> Drawn(drawable.bitmap.asImageBitmap())
        else -> null
    }
} catch (_: IOException) {
    null
} catch (_: OutOfMemoryError) {
    null
}

/** Over the whole room that it is given. */
@Composable
internal fun DrawnView(drawn: Drawn, modifier: Modifier = Modifier) {
    val plays = LocalMotion.current
    if (drawn.still != null) {
        Image(drawn.still, null, modifier, contentScale = ContentScale.FillBounds)
    } else if (drawn.moving != null) {
        Image(remember(drawn, plays) { Moving(drawn.moving, plays) }, null, modifier, contentScale = ContentScale.FillBounds)
    }
}

/** Plays for as long as it is on the screen. */
private class Moving(private val drawable: AnimatedImageDrawable, private val plays: Boolean) :
    Painter(),
    RememberObserver {
    private var picture by mutableIntStateOf(0)
    private val handler = Handler(Looper.getMainLooper())
    private val asks =
        object : Drawable.Callback {
            override fun invalidateDrawable(who: Drawable) {
                picture++
            }

            override fun scheduleDrawable(who: Drawable, what: Runnable, at: Long) {
                handler.postAtTime(what, who, at)
            }

            override fun unscheduleDrawable(who: Drawable, what: Runnable) = handler.removeCallbacks(what, who)
        }

    override val intrinsicSize get() = Size(drawable.intrinsicWidth.toFloat(), drawable.intrinsicHeight.toFloat())

    override fun DrawScope.onDraw() {
        // Read here, so that the next picture draws anew and nothing else.
        picture
        drawable.setBounds(0, 0, size.width.roundToInt(), size.height.roundToInt())
        drawIntoCanvas { drawable.draw(it.nativeCanvas) }
    }

    override fun onRemembered() {
        drawable.callback = asks
        if (plays) drawable.start()
    }

    override fun onForgotten() {
        drawable.stop()
        drawable.callback = null
    }

    override fun onAbandoned() = Unit
}
