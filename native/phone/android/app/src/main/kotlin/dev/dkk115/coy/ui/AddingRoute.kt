package dev.dkk115.coy.ui

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.MediaStore
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.FileProvider
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.store.MOST_PICTURES
import dev.dkk115.coy.store.Slot
import dev.dkk115.coy.ui.conversation.Adding
import dev.dkk115.coy.ui.parts.rememberLeave
import java.io.File
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter

/** What puts pictures and files to the message of [slot]: the phone's picker, its camera, its files, and what is handed over at the field. */
@Composable
internal fun rememberAdding(app: CoyApp, slot: Slot, metered: Boolean): Adding {
    val context = LocalContext.current
    val now by rememberUpdatedState(metered)
    // What the line under the files said when the person went to pick: they may be back on another network.
    var said by rememberSaveable { mutableStateOf(false) }
    // Where the camera writes. The phone may end the app while the camera has the screen.
    var taken by rememberSaveable { mutableStateOf<String?>(null) }
    var wantsCamera by remember { mutableStateOf(false) }
    val go = remember { arrayOf<(Adding.Way) -> Unit>({}) }
    val adding =
        remember(app, slot) {
            Adding(
                camera = context.hasCamera(),
                go = { go[0](it) },
                receive = { pictures, files ->
                    if (pictures.isNotEmpty()) app.attaching.pictures(slot, pictures, brief = true)
                    if (files.isNotEmpty()) app.attaching.files(slot, files, now)
                },
            )
        }

    /** Leaves for another app. A phone may have none for it, and then nothing happens. */
    fun away(start: () -> Unit) {
        adding.open = false
        adding.away = true
        try {
            start()
        } catch (_: ActivityNotFoundException) {
            adding.away = false
        }
    }
    val pictures =
        rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(MOST_PICTURES)) { picked ->
            adding.away = false
            if (picked.isNotEmpty()) app.attaching.pictures(slot, picked)
        }
    val files =
        rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { picked ->
            adding.away = false
            if (picked.isNotEmpty()) app.attaching.files(slot, picked, said)
        }
    val camera =
        rememberLauncherForActivityResult(OnePicture()) { there ->
            adding.away = false
            taken?.takeIf { there }?.let { app.attaching.pictures(slot, listOf(Uri.parse(it))) }
            taken = null
        }
    val take = { away { camera.launch(context.newPicture().also { taken = it.toString() }) } }
    val leave = rememberLeave(Manifest.permission.CAMERA) { given -> if (given && wantsCamera && adding.open) take() }
    SideEffect {
        adding.cameraRefused = leave.refusedForGood
        go[0] = { way ->
            wantsCamera = way == Adding.Way.Camera
            when (way) {
                Adding.Way.Pictures -> {
                    away {
                        pictures.launch(
                            PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly, MOST_PICTURES, isOrderedSelection = true),
                        )
                    }
                }

                Adding.Way.Camera -> {
                    if (leave.given) take() else leave.ask()
                }

                Adding.Way.Files -> {
                    said = now
                    away { files.launch(arrayOf("*/*")) }
                }
            }
        }
    }
    return adding
}

private fun Context.hasCamera() = Intent(MediaStore.ACTION_IMAGE_CAPTURE).resolveActivity(packageManager) != null

/** The folder in which the phone's camera may write for the app. The manifest and `taken.xml` say the same. */
private const val TAKEN = "taken"
private const val LEFT_MS = 60 * 60 * 1_000L

/** Where the next picture goes. Those of before are copied by then, or were never wanted. */
private fun Context.newPicture(): Uri = inTaken("photo-${DateTimeFormatter.ofPattern("yyyyMMdd-HHmmss").format(LocalDateTime.now())}.jpg")

/** An address for [name] in that folder, once [write] has put there what is known already. */
internal fun Context.inTaken(name: String, write: (File) -> Unit = {}): Uri {
    val folder = File(cacheDir, TAKEN).apply { mkdirs() }
    folder.listFiles().orEmpty().filter { System.currentTimeMillis() - it.lastModified() > LEFT_MS }.forEach { it.deleteRecursively() }
    val file = File(folder, name)
    file.parentFile?.mkdirs()
    write(file)
    return FileProvider.getUriForFile(this, "$packageName.$TAKEN", file)
}

/** One picture from the phone's camera. The right to write there goes with the clip: Android 18 does not find the address elsewhere any more. */
private class OnePicture : ActivityResultContracts.TakePicture() {
    override fun createIntent(context: Context, input: Uri): Intent = super.createIntent(context, input).apply { clipData = ClipData.newRawUri(null, input) }
}
