package dev.dkk115.coy.ui.pairing

import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader

/** Finds a QR code in a picture of the camera, on the phone itself. One for each thread. */
class QrReader {
    private val reader = QRCodeReader()
    private var looks = 0

    /** [light]: the brightness of each pixel, in lines of [stride] of which the first [width] are the picture. */
    fun read(light: ByteArray, stride: Int, width: Int, height: Int): String? {
        // Every other picture is looked at closely. That finds a small or tilted code, and takes several times as long.
        val hints = if (looks++ % 2 == 0) emptyMap() else mapOf(DecodeHintType.TRY_HARDER to true)
        val source = PlanarYUVLuminanceSource(light, stride, height, 0, 0, width, height, false)
        return try {
            reader.decode(BinaryBitmap(HybridBinarizer(source)), hints).text
        } catch (_: ReaderException) {
            null
        } finally {
            reader.reset()
        }
    }
}
