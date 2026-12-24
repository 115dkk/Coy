package dev.dkk115.coy.core

import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import java.io.File
import java.util.concurrent.CountDownLatch

/** Another app that has files to share: `content://other.app/<path>`. */
open class FakeSource : ContentProvider() {
    /** What it says of the size, when that is not so. */
    var claims: Long? = null
    var calls: String? = null

    override fun onCreate() = true

    private fun file(uri: Uri) = File(uri.path.orEmpty())

    override fun query(uri: Uri, columns: Array<String>?, where: String?, args: Array<String>?, order: String?): Cursor =
        MatrixCursor(arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)).apply {
            addRow(
                arrayOf<Any>(
                    calls ?: file(uri).name,
                    claims ?: file(uri).length(),
                ),
            )
        }

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor = ParcelFileDescriptor.open(file(uri), ParcelFileDescriptor.parseMode(mode))

    override fun getType(uri: Uri): String? = null

    override fun insert(uri: Uri, values: ContentValues?): Uri? = null

    override fun delete(uri: Uri, where: String?, args: Array<String>?) = 0

    override fun update(uri: Uri, values: ContentValues?, where: String?, args: Array<String>?) = 0

    companion object {
        const val AUTHORITY = "other.app"

        fun of(file: File): Uri = Uri.Builder().scheme("content").authority(AUTHORITY).path(file.path).build()
    }
}

/** One that does not answer before a test lets it. */
class StuckSource : FakeSource() {
    val until = CountDownLatch(1)

    override fun query(uri: Uri, columns: Array<String>?, where: String?, args: Array<String>?, order: String?): Cursor =
        until.await().let { super.query(uri, columns, where, args, order) }

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor = until.await().let { super.openFile(uri, mode) }
}
