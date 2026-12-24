package dev.dkk115.coy.ui.settings

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.selectable
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.R
import dev.dkk115.coy.core.SharedFolder
import dev.dkk115.coy.model.Asking
import dev.dkk115.coy.ui.Places
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Group
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Line
import dev.dkk115.coy.ui.parts.Lines
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text

internal val Asking.title: Int
    get() =
        when (this) {
            Asking.Always -> R.string.receive_always
            Asking.OnMobile -> R.string.receive_mobile
            Asking.Never -> R.string.receive_never
        }

/** When the person is asked before a file is received, and where files land. [folder]: the one that was chosen; null for `Download/Coy`. */
@Composable
fun ReceivingScreen(
    asking: Asking,
    folder: String?,
    onAsking: (Asking) -> Unit,
    onFolder: () -> Unit,
    onUsualFolder: () -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    SettingsPage(text(R.string.receive_files), onBack, modifier) {
        Group(text(R.string.receive_ask)) {
            val each =
                Asking.entries.map { one ->
                    val why =
                        when (one) {
                            Asking.Always -> R.string.receive_always_why
                            Asking.OnMobile -> R.string.receive_mobile_why
                            Asking.Never -> R.string.receive_never_why
                        }
                    @Composable { Chosen(text(one.title), text(why), one == asking) { onAsking(one) } }
                }
            Lines(*each.toTypedArray())
        }
        Group(text(R.string.receive_folder)) {
            val back = @Composable { Line(text(R.string.receive_folder_usual), under = USUAL, icon = Icons.Back, leads = false, onClick = onUsualFolder) }
            val lines =
                listOfNotNull<@Composable () -> Unit>(
                    { Line(folder ?: USUAL, icon = Icons.Folder, under = text(R.string.receive_folder_change), onClick = onFolder) },
                    back.takeIf { folder != null },
                )
            Lines(*lines.toTypedArray())
            Text(text(R.string.receive_folder_why), Modifier.padding(horizontal = 14.dp), color = Coy.colors.muted, style = Type.meta.breaking)
        }
    }
}

private val USUAL = SharedFolder.FOLDER.trimEnd('/')

/** One of several of which one holds. */
@Composable
private fun Chosen(title: String, why: String, chosen: Boolean, onChoose: () -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .selectable(chosen, role = Role.RadioButton, onClick = onChoose)
            .heightIn(min = 56.dp)
            .padding(horizontal = 14.dp, vertical = 10.dp),
        Arrangement.spacedBy(14.dp),
        Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Text(title, style = Type.entry.breaking)
            Text(why, color = Coy.colors.muted, style = Type.body.breaking)
        }
        Glyph(Icons.Check, Modifier.alpha(if (chosen) 1f else 0f), tint = Coy.colors.accent)
    }
}

/** What a person calls the folder: the last parts of the way to it. */
private fun nameOf(context: Context, folder: Uri): String {
    val at = DocumentsContract.buildDocumentUriUsingTree(folder, DocumentsContract.getTreeDocumentId(folder))
    val name =
        try {
            context.contentResolver.query(at, arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME), null, null, null)?.use {
                if (it.moveToFirst()) it.getString(0) else null
            }
        } catch (_: RuntimeException) {
            // The memory card is out, or the app that has the folder is gone.
            null
        }
    return name ?: DocumentsContract.getTreeDocumentId(folder).substringAfter(':').ifEmpty { "$folder" }
}

@Composable
internal fun ReceivingRoute(app: CoyApp, places: Places) {
    val asking by app.porter.asking.collectAsStateWithLifecycle()
    val folder by app.landing.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val choose =
        rememberLauncherForActivityResult(OnThisPhone()) { picked ->
            if (picked != null) {
                // For good: files are received while nobody looks.
                context.contentResolver.takePersistableUriPermission(picked, Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
                app.landIn(picked)
            }
        }
    ReceivingScreen(
        asking,
        remember(folder) { folder?.let { nameOf(context, it) } },
        app.porter::ask,
        onFolder = {
            try {
                choose.launch(folder)
            } catch (_: ActivityNotFoundException) {
                // A phone without a file manager keeps the usual folder.
            }
        },
        onUsualFolder = { app.landIn(null) },
        onBack = places::back,
    )
}

/** Folders of the phone and its memory card: a file is written to by many small pieces, which one in a cloud does not take. */
private class OnThisPhone : ActivityResultContracts.OpenDocumentTree() {
    override fun createIntent(context: Context, input: Uri?): Intent = super.createIntent(context, input).putExtra(Intent.EXTRA_LOCAL_ONLY, true)
}
