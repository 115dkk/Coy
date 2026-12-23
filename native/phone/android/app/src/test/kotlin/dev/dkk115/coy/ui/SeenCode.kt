package dev.dkk115.coy.ui

import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.rotate
import com.google.zxing.BarcodeFormat
import com.google.zxing.qrcode.QRCodeWriter

/** What a camera sees that is held before a computer: there is none on this machine. */
@Composable
fun SeenCode(modifier: Modifier) {
    val code = remember { QRCodeWriter().encode("coy-pair:1:" + "Zm9vYmFy".repeat(12), BarcodeFormat.QR_CODE, 0, 0) }
    Canvas(modifier) {
        drawRect(Brush.linearGradient(listOf(Color(0xFF3A3F47), Color(0xFF171A1F))))
        rotate(-3f) {
            val side = size.minDimension * 0.56f
            val corner = Offset((size.width - side) / 2, (size.height - side) / 2)
            drawRect(Color(0xFFE9ECF0), corner, Size(side, side))
            val module = side / code.width
            for (x in 0 until code.width) {
                for (y in 0 until code.height) {
                    if (code.get(x, y)) drawRect(Color(0xFF1D2025), corner + Offset(x * module, y * module), Size(module * 1.04f, module * 1.04f))
                }
            }
        }
    }
}
