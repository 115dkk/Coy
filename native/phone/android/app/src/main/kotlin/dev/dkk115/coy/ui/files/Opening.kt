package dev.dkk115.coy.ui.files

import android.app.DownloadManager
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import dev.dkk115.coy.core.SharedFolder
import dev.dkk115.coy.core.kindOf
import java.io.IOException

/** The file is an app. Opening it leads to the phone's own installer, which asks the person. */
fun isApp(name: String) = name.endsWith(".apk", ignoreCase = true)

/** Shows a file that has landed in the app that the person uses for such ones. */
fun viewing(place: String, name: String): Intent = Intent(Intent.ACTION_VIEW)
    .setDataAndType(Uri.parse(place), kindOf(name))
    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)

private fun sharing(place: String, name: String): Intent {
    val at = Uri.parse(place)
    val send = Intent(Intent.ACTION_SEND).setType(kindOf(name)).putExtra(Intent.EXTRA_STREAM, at).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    // The sheet shows a picture of it only when it can read it as well.
    send.clipData = ClipData.newRawUri(null, at)
    return Intent.createChooser(send, null)
}

/** The folder that a file lies in, in the phone's own file manager. [folder]: the one that the person chose; null for `Download/Coy`. */
private fun showing(folder: Uri?): Intent {
    val at =
        if (folder == null) {
            DocumentsContract.buildDocumentUri("com.android.externalstorage.documents", "primary:${SharedFolder.FOLDER.trimEnd('/')}")
        } else {
            DocumentsContract.buildDocumentUriUsingTree(folder, DocumentsContract.getTreeDocumentId(folder))
        }
    return Intent(Intent.ACTION_VIEW).setDataAndType(at, DocumentsContract.Document.MIME_TYPE_DIR).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
}

/** What can be done with a file that has landed. [open], [share] and [folder] answer false when the phone has nothing that does it. */
class Opener(private val context: Context) {
    /** The person may have moved it since, or thrown it away. It asks another app, and may take its time. */
    fun isThere(place: String): Boolean = try {
        context.contentResolver.openFileDescriptor(Uri.parse(place), "r")?.use { true } == true
    } catch (_: IOException) {
        false
    } catch (_: RuntimeException) {
        false
    }

    fun open(place: String, name: String) = start(viewing(place, name))

    fun share(place: String, name: String) = start(sharing(place, name))

    fun folder(place: String): Boolean {
        val at = Uri.parse(place)
        // One in a folder that was chosen says which it is, also when another one is chosen since.
        val tree = if (DocumentsContract.isTreeUri(at)) DocumentsContract.buildTreeDocumentUri(at.authority, DocumentsContract.getTreeDocumentId(at)) else null
        return start(showing(tree)) || start(Intent(DownloadManager.ACTION_VIEW_DOWNLOADS))
    }

    private fun start(intent: Intent): Boolean = try {
        context.startActivity(intent)
        true
    } catch (_: ActivityNotFoundException) {
        false
    } catch (_: SecurityException) {
        false
    }
}
