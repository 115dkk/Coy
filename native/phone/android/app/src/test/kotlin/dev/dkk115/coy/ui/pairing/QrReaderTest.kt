package dev.dkk115.coy.ui.pairing

import com.google.zxing.BarcodeFormat
import com.google.zxing.EncodeHintType
import com.google.zxing.qrcode.QRCodeWriter
import com.google.zxing.qrcode.decoder.ErrorCorrectionLevel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.util.Random
import kotlin.math.cos
import kotlin.math.roundToInt
import kotlin.math.sin

/** Codes as a camera sees them that is held before a screen. */
class QrReaderTest {
    /** As long as an invitation with eight addresses gets. */
    private val text = "coy-pair:1:" + (0 until 250).joinToString("") { "${"AZaz09-_"[it * 7 % 8]}" }

    /** The brightness of a picture with the code in it: [module] pixels a module, turned by [degrees], a little out of focus and noisy. */
    private fun seen(module: Float, degrees: Double, dark: Int = 60, light: Int = 200, stride: Int = WIDTH, text: String = this.text): ByteArray {
        val code = QRCodeWriter().encode(text, BarcodeFormat.QR_CODE, 0, 0, mapOf(EncodeHintType.ERROR_CORRECTION to ErrorCorrectionLevel.M))
        val turn = Math.toRadians(degrees)
        val noise = Random(1)

        fun at(x: Float, y: Float): Int {
            val dx = (x - WIDTH / 2) / module
            val dy = (y - HEIGHT / 2) / module
            val column = (dx * cos(turn) + dy * sin(turn) + code.width / 2f).toFloat()
            val row = (-dx * sin(turn) + dy * cos(turn) + code.height / 2f).toFloat()
            if (column < 0 || row < 0 || column >= code.width || row >= code.height) return 110
            return if (code.get(column.toInt(), row.toInt())) dark else light
        }
        return ByteArray(stride * HEIGHT) { place ->
            val x = place % stride
            val y = place / stride
            if (x >= WIDTH) return@ByteArray 0
            var sum = 0
            for (i in -1..1) for (j in -1..1) sum += at(x + i * 0.7f, y + j * 0.7f)
            (sum / 9f + noise.nextGaussian() * 8).roundToInt().coerceIn(0, 255).toByte()
        }
    }

    private fun read(picture: ByteArray, stride: Int = WIDTH): String? {
        val reader = QrReader()
        // One look in two is the thorough one.
        return reader.read(picture, stride, WIDTH, HEIGHT) ?: reader.read(picture, stride, WIDTH, HEIGHT)
    }

    @Test
    fun `reads the longest invitation from small, turned and pale codes`() {
        assertEquals(text, read(seen(6f, 0.0)))
        assertEquals("from across the table", text, read(seen(4f, 0.0)))
        assertEquals("the phone held upright", text, read(seen(6f, 90.0)))
        assertEquals("held askew", text, read(seen(6f, 17.0)))
        assertEquals("on a dim screen", text, read(seen(6f, 4.0, dark = 90, light = 150)))
    }

    @Test
    fun `lines that are longer than the picture are no trouble`() {
        assertEquals(text, read(seen(6f, 0.0, stride = WIDTH + 64), WIDTH + 64))
    }

    @Test
    fun `finds nothing where nothing is, and reads on after that`() {
        val reader = QrReader()
        assertNull(reader.read(ByteArray(WIDTH * HEIGHT) { 120 }, WIDTH, WIDTH, HEIGHT))
        assertEquals("https://example.com", read(seen(9f, 0.0, text = "https://example.com")))
    }

    private companion object {
        const val WIDTH = 1280
        const val HEIGHT = 960
    }
}
