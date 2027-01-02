package dev.dkk115.coy.ui.reader

import android.graphics.Bitmap
import androidx.core.graphics.createBitmap
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.ByteArrayOutputStream

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37])
class DrawingTest {
    private fun bytes(name: String) = checkNotNull(javaClass.getResourceAsStream("/pictures/$name")).readBytes()

    @Test
    fun `a picture that plays is told from one that stands still`() {
        assertNotNull(drawn(bytes("moving.gif"))?.moving)
        for (still in listOf("still.png", "still.jpg", "still.webp", "still.bmp")) assertNotNull(still, drawn(bytes(still))?.still)
    }

    @Test
    fun `what the phone cannot draw is no picture, and none is larger in the memory than the phone can draw`() {
        assertNull(drawn("no picture".toByteArray()))
        assertNull(drawn(bytes("still.png").copyOf(20)))
        val long = ByteArrayOutputStream().also { createBitmap(8_192, 16).compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
        assertEquals(4_096 to 8, drawn(long)?.let { it.width to it.height })
    }
}
