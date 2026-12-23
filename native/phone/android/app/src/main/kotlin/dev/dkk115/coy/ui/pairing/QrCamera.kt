package dev.dkk115.coy.ui.pairing

import android.util.Size
import androidx.camera.compose.CameraXViewfinder
import androidx.camera.core.CameraSelector
import androidx.camera.core.CameraState
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.SurfaceRequest
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.lifecycle.awaitInstance
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.asFlow
import androidx.lifecycle.compose.LocalLifecycleOwner
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.asExecutor
import kotlinx.coroutines.launch

/**
 * What the camera sees, and the text of each QR code in it; null for each picture without one. No picture is kept. [onBroken]: there is no
 * camera, or it does not start.
 */
@Composable
fun QrCamera(onRead: (String?) -> Unit, onBroken: () -> Unit, modifier: Modifier = Modifier) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val read by rememberUpdatedState(onRead)
    val broken by rememberUpdatedState(onBroken)
    var surface by remember { mutableStateOf<SurfaceRequest?>(null) }
    LaunchedEffect(context, owner) {
        var cameras: ProcessCameraProvider? = null
        try {
            cameras = ProcessCameraProvider.awaitInstance(context.applicationContext)
            val seen = Preview.Builder().build().apply { setSurfaceProvider { surface = it } }
            val reader = QrReader()
            val found = this
            val read = { image: ImageProxy ->
                val text = image.use { reader.read(it) }
                found.launch { read(text) }
                Unit
            }
            val looked =
                ImageAnalysis
                    .Builder()
                    .setResolutionSelector(LARGE_ENOUGH)
                    .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                    .build()
                    .apply { setAnalyzer(Dispatchers.Default.limitedParallelism(1).asExecutor(), read) }
            val which = listOf(CameraSelector.DEFAULT_BACK_CAMERA, CameraSelector.DEFAULT_FRONT_CAMERA).first(cameras::hasCamera)
            val camera = cameras.bindToLifecycle(owner, which, seen, looked)
            // One that another app holds comes back by itself.
            camera.cameraInfo.cameraState.asFlow().collect { if (it.error?.type == CameraState.ErrorType.CRITICAL) broken() }
        } catch (stopped: CancellationException) {
            throw stopped
        } catch (_: Exception) {
            // Phones fail here in ways of their own, and for the person they are all one.
            broken()
        } finally {
            cameras?.unbindAll()
        }
    }
    surface?.let { CameraXViewfinder(it, modifier) }
}

/** The modules of a code across a table are a few pixels wide in this. */
private val LARGE_ENOUGH =
    ResolutionSelector
        .Builder()
        .setResolutionStrategy(ResolutionStrategy(Size(1280, 960), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER))
        .build()

private fun QrReader.read(image: ImageProxy): String? {
    val light = image.planes[0]
    val bytes = ByteArray(light.buffer.remaining()).also { light.buffer.get(it) }
    // The last line may end with the picture and not with its stride.
    val whole = if (bytes.size >= light.rowStride * image.height) bytes else bytes.copyOf(light.rowStride * image.height)
    return read(whole, light.rowStride, image.width, image.height)
}
