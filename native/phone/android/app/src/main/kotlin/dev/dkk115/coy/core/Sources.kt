package dev.dkk115.coy.core

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.FileUtils
import android.os.ParcelFileDescriptor
import android.os.ParcelFileDescriptor.MODE_READ_ONLY
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException

/** A file that another app hands over. [size]: null when it does not say. */
data class Handed(val at: Uri, val name: String, val size: Long?)

/**
 * The files that are sent, each by a word that names it also after the app was ended.
 *
 * What the person picks in the app may be read for as long as they like: the phone keeps that right, and the file is read where it lies. What
 * another app shares may be read only until its share is over. The service holds that right for as long as it runs. A share that is small is
 * copied into the app's own folder, so it goes even when the phone was off in between.
 */
class Sources(private val context: Context, private val copies: File) {
    private val resolver: ContentResolver get() = context.contentResolver

    /** What the other app says of the file. It may take its time, or not answer at all. */
    fun look(at: Uri): Handed {
        var name: String? = null
        var size: Long? = null
        try {
            resolver.query(at, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use {
                if (it.moveToFirst()) {
                    name = it.getColumnIndex(OpenableColumns.DISPLAY_NAME).takeIf { place -> place >= 0 }?.let(it::getString)
                    size = it.getColumnIndex(OpenableColumns.SIZE).takeIf { place -> place >= 0 && !it.isNull(place) }?.let(it::getLong)
                }
            }
        } catch (_: RuntimeException) {
            // It is found out when the file is read.
        }
        return Handed(at, name?.ifBlank { null } ?: at.lastPathSegment?.substringAfterLast('/') ?: "file", size?.takeIf { it >= 0 })
    }

    /**
     * Gets a file ready to be sent under [id], and answers what it goes by. [copy]: it is a share, and there is room for it. One that is no
     * file on a disk is copied in any case: it can be read only once, from its beginning.
     */
    fun take(file: Handed, id: String, copy: Boolean): Source {
        if (keep(file.at)) return Source(file.at.toString(), borrowed = false)
        if (copy || !isOnDisk(file.at)) {
            try {
                return Source(copied(file.at, id), borrowed = false)
            } catch (_: IOException) {
                copyOf(id).delete()
            } catch (_: RuntimeException) {
                copyOf(id).delete()
            }
        }
        return Source(file.at.toString(), borrowed = true)
    }

    /** [borrowed]: it can be read for as long as the share is held, and not after that. */
    data class Source(val reference: String, val borrowed: Boolean)

    /** Asks for the right to read it from now on, which only the phone's own picker gives. */
    private fun keep(at: Uri): Boolean = DocumentsContract.isDocumentUri(context, at) &&
        try {
            resolver.takePersistableUriPermission(at, Intent.FLAG_GRANT_READ_URI_PERMISSION)
            true
        } catch (_: SecurityException) {
            false
        }

    private fun isOnDisk(at: Uri): Boolean = try {
        read(at).use { OsConstants.S_ISREG(Os.fstat(it.fileDescriptor).st_mode) && Os.fstat(it.fileDescriptor).st_mtime > 0 }
    } catch (_: IOException) {
        true
    } catch (_: ErrnoException) {
        true
    } catch (_: RuntimeException) {
        true
    }

    private fun read(at: Uri): ParcelFileDescriptor = resolver.openFileDescriptor(at, "r") ?: throw FileNotFoundException("$at")

    private fun copyOf(id: String) = File(copies, id)

    private fun copied(at: Uri, id: String): String {
        copies.mkdirs()
        val copy = copyOf(id)
        read(at).use { from -> copy.outputStream().use { to -> FileUtils.copy(from.fileDescriptor, to.fd) } }
        return copy.path
    }

    /** Opens what [take] has answered. */
    fun open(reference: String): ParcelFileDescriptor =
        if (reference.startsWith(copies.path)) ParcelFileDescriptor.open(File(reference), MODE_READ_ONLY) else read(Uri.parse(reference))

    /** The ids of the files that lie copied here. */
    fun copied(): Set<String> = copies.list().orEmpty().toSet()

    /** A file has gone out, or never will. */
    fun drop(id: String) {
        copyOf(id).delete()
    }

    /** The rights to read what was picked, but for [wanted]: the phone keeps a few hundred for each app and forgets the oldest behind that. */
    fun release(wanted: Set<String>) =
        resolver.persistedUriPermissions.filter { it.isReadPermission && !it.isWritePermission && it.uri.toString() !in wanted }.forEach {
            try {
                resolver.releasePersistableUriPermission(it.uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
            } catch (_: SecurityException) {
                // The app that had the file is gone.
            }
        }

    fun room(): Long = copies.apply { mkdirs() }.usableSpace

    companion object {
        /** A share up to this size is copied: what is written or spoken into a phone, and some photos. */
        private const val SMALL = 256L * 1024 * 1024

        /** Only addresses of other apps: one of a file by its path could name what is private to this one. */
        fun isFromElsewhere(at: Uri, own: String) = at.scheme == ContentResolver.SCHEME_CONTENT && at.authority?.startsWith(own) != true

        /** Whether a share of these sizes is copied, with [room] bytes free: never more than a tenth of what is left. */
        fun copies(sizes: List<Long?>, room: Long): Boolean = sizes.all { it != null } && sizes.sumOf { it ?: 0 } <= minOf(SMALL, room / 10)
    }
}
