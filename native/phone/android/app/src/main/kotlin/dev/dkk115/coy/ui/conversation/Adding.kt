package dev.dkk115.coy.ui.conversation

import android.content.ClipDescription
import android.net.Uri
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.content.ReceiveContentListener
import androidx.compose.foundation.content.TransferableContent
import androidx.compose.foundation.content.consume
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.PlatformTextInputInterceptor
import androidx.compose.ui.platform.PlatformTextInputMethodRequest
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.core.view.inputmethod.EditorInfoCompat
import dev.dkk115.coy.R
import dev.dkk115.coy.core.Sources
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Line
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text

/** How something comes to a message. [camera]: the phone has one. */
@Stable
class Adding(
    open: Boolean = false,
    val camera: Boolean = true,
    private val go: (Way) -> Unit = {},
    /** What a keyboard, the clipboard or another app hands over. The right to read it may end with the call. */
    val receive: (pictures: List<Uri>, files: List<Uri>) -> Unit = { _, _ -> },
) {
    enum class Way { Pictures, Camera, Files }

    /** The person is choosing one of them. */
    var open by mutableStateOf(open)

    /** They are in another app for it. */
    var away by mutableStateOf(false)

    /** The phone does not let the app use the camera and asks no more: from here the way leads to its settings. */
    var cameraRefused by mutableStateOf(false)

    fun by(way: Way) = go(way)
}

/**
 * [where]: what is said of the files, which go another way than the pictures. [names]: what else the message can speak of, and [begin] starts
 * with such a name.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun AddSheet(add: Adding, where: String, names: Names? = null, begin: (Char) -> Unit = {}) {
    val colors = Coy.colors
    ModalBottomSheet(
        onDismissRequest = { add.open = false },
        sheetState = rememberBottomSheetState(SheetValue.Hidden, enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded)),
        containerColor = if (colors.dark) colors.band else colors.base,
        scrimColor = colors.scrim,
        dragHandle = null,
    ) { AddDetail(add, where, names, begin) }
}

@Composable
internal fun AddDetail(add: Adding, where: String, names: Names? = null, begin: (Char) -> Unit = {}) {
    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(bottom = 12.dp)) {
        Text(
            text(R.string.add_to_message),
            Modifier.padding(start = Edge, end = Edge, top = 18.dp, bottom = 4.dp).semantics { heading() },
            style = Type.title,
        )
        val line = Modifier.padding(horizontal = Edge - 14.dp)
        Line(text(R.string.photos), line, icon = Icons.Picture, leads = false) { add.by(Adding.Way.Pictures) }
        if (add.camera) {
            val how = text(R.string.camera_settings).takeIf { add.cameraRefused }
            Line(text(R.string.camera), line, under = how, icon = Icons.Camera, leads = add.cameraRefused) { add.by(Adding.Way.Camera) }
        }
        Line(text(R.string.file), line, under = where, icon = Icons.File, leads = false) { add.by(Adding.Way.Files) }
        if (names?.files != null) Line(text(R.string.project_files), line, icon = Icons.Folder, leads = false) { begin(FILE_SIGN) }
        if (names != null) Line(text(R.string.start_skills), line, icon = Icons.Skill, leads = false) { begin(SKILL_SIGN) }
    }
}

/**
 * Takes the pictures and files that a keyboard hands over, that are pasted or dropped, and leaves the text to the field. [own]: the name of
 * this app, whose own files nobody else has it send. [kindOf]: what another app says that an address leads to.
 */
@OptIn(ExperimentalFoundationApi::class)
internal class Receiving(private val own: String, private val kindOf: (Uri) -> String?, private val add: () -> Adding) : ReceiveContentListener {
    /** Something is held over the field that can be dropped there. */
    var over by mutableStateOf(false)
        private set

    override fun onDragEnter() {
        over = true
    }

    override fun onDragExit() {
        over = false
    }

    override fun onDragEnd() {
        over = false
    }

    override fun onReceive(transferableContent: TransferableContent): TransferableContent? {
        val said = transferableContent.clipMetadata.clipDescription
        val pictures = ArrayList<Uri>()
        val files = ArrayList<Uri>()
        val left =
            transferableContent.consume { item ->
                val at = item.uri?.takeIf { Sources.isFromElsewhere(it, own) }
                val picture = at != null && isPicture(at, said)
                when {
                    at == null -> false

                    picture -> pictures.add(at)

                    // A text that has an address besides is a text.
                    item.text.isNullOrEmpty() -> files.add(at)

                    else -> false
                }
            }
        if (pictures.isNotEmpty() || files.isNotEmpty()) add().receive(pictures, files)
        return left
    }

    /** What is handed over says its kind once for all that is in it. Where that leaves it open, the app that has the thing is asked. */
    private fun isPicture(at: Uri, said: ClipDescription): Boolean {
        val kinds = List(said.mimeTypeCount) { said.getMimeType(it) }
        if (kinds.isNotEmpty() && kinds.all { it.isPicture() }) return true
        return kindOf(at)?.isPicture() ?: kinds.any { it.isPicture() }
    }

    private fun String.isPicture() = startsWith("image/")
}

/** What a field takes. The kinds of picture come first and by name: Samsung's keyboard hands over none where the general kind leads. */
private val TAKES = arrayOf("image/*", "image/png", "image/jpeg", "image/gif", "image/webp", "video/*", "*/*")

internal val TellsKinds =
    PlatformTextInputInterceptor { request, next ->
        next.startInputMethod(
            PlatformTextInputMethodRequest { info -> request.createInputConnection(info).also { EditorInfoCompat.setContentMimeTypes(info, TAKES) } },
        )
    }
