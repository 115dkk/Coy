package dev.dkk115.coy.core

import android.content.ContentResolver
import android.content.ContentUris
import android.content.ContentValues
import android.content.Context
import android.net.Uri
import android.os.Bundle
import android.os.Environment
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.provider.MediaStore
import android.system.ErrnoException
import android.system.OsConstants
import android.webkit.MimeTypeMap
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException

/** What a file is, by the ending of its name. */
fun kindOf(name: String): String =
    MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase()) ?: "application/octet-stream"

/**
 * Where files land on this phone: `Download/Coy`, or a folder that the person has chosen. The library writes them, over the descriptors that
 * are opened here.
 *
 * In `Download/Coy` a file is one of the phone's [MediaStore] from its first byte, as an entry that is pending: only this app sees it, and it
 * does not have to be copied when it is whole. The phone throws a pending entry away seven days after it was last called one, on a night on
 * which it charges, so it is called one again each time it is opened. It is there after a restart of the phone and after an update of the app.
 *
 * In another folder it is a hidden document that gets its name at the end. [folder]: the address of that folder; null for `Download/Coy`. It
 * says where the next file is made. One that was begun stays where it is.
 *
 * [handOver]: gives a descriptor away for good, which the machine that runs the tests does not know how to.
 */
class SharedFolder(
    private val context: Context,
    private val folder: () -> Uri?,
    private val sources: Sources,
    private val handOver: (ParcelFileDescriptor) -> Int = ParcelFileDescriptor::detachFd,
) : FileDrawer {
    private val resolver: ContentResolver get() = context.contentResolver
    private val downloads = MediaStore.Downloads.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)

    override fun create(id: String): String = asking {
        val name = "$MARK$id$PART"
        val tree = folder()
        val made =
            if (tree != null) {
                val parent = DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))
                DocumentsContract.createDocument(resolver, parent, ANYTHING, ".$name")
            } else {
                val entry =
                    ContentValues().apply {
                        put(MediaStore.MediaColumns.DISPLAY_NAME, name)
                        put(MediaStore.MediaColumns.MIME_TYPE, ANYTHING)
                        put(MediaStore.MediaColumns.RELATIVE_PATH, FOLDER)
                        put(MediaStore.MediaColumns.IS_PENDING, 1)
                    }
                resolver.insert(downloads, entry)
            }
        (made ?: throw IOException("the phone makes no file")).toString()
    }

    override fun open(place: String): Int = asking {
        val at = Uri.parse(place)
        if (!isOpen(at)) throw FileNotFoundException(place)
        if (at.isMedia()) resolver.update(at, pending(), null, null)
        handOver(resolver.openFileDescriptor(at, "rw") ?: throw IOException("the phone opens no file"))
    }

    /** It is there and has not landed. */
    private fun isOpen(at: Uri): Boolean = if (at.isMedia()) {
        ask(at, MediaStore.MediaColumns.IS_PENDING) { it.getInt(0) == 1 } == true
    } else {
        val name = nameOf(at)
        if (name == null && isAway(at)) throw IOException("the folder cannot be reached")
        // Where a document keeps its address with a new name, the name tells.
        name != null && name.endsWith(PART) && MARK in name
    }

    /** What a document is called. Null when it is not there, or when the app may not look any more. */
    private fun nameOf(at: Uri): String? = try {
        ask(at, Document.COLUMN_DISPLAY_NAME) { it.getString(0) }
    } catch (_: SecurityException) {
        null
    }

    /**
     * The folder of a document cannot be reached, and files still go there: the memory card may be put in again, or the person may allow it
     * again. In one that they gave up for another nobody goes on, and the file begins anew where the next ones go.
     */
    private fun isAway(at: Uri): Boolean {
        val id = DocumentsContract.getTreeDocumentId(at)
        if (nameOf(DocumentsContract.buildDocumentUriUsingTree(at, id)) != null) return false
        return folder().let { it != null && it.authority == at.authority && DocumentsContract.getTreeDocumentId(it) == id }
    }

    override fun land(place: String, name: String): LandedFile? = asking {
        val at = Uri.parse(place)
        if (at.isMedia()) landMedia(at, name) else landDocument(at, name)
    }

    private fun landMedia(at: Uri, name: String): LandedFile? {
        if (File(shared(), name).exists()) return null
        val whole =
            ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, name)
                put(MediaStore.MediaColumns.MIME_TYPE, kindOf(name))
                put(MediaStore.MediaColumns.IS_PENDING, 0)
            }
        if (resolver.update(at, whole, null, null) == 0) throw FileNotFoundException("$at")
        // Another app may have been faster. The phone gives the file a name of its own then, and replaces nothing.
        return LandedFile(ask(at, MediaStore.MediaColumns.DISPLAY_NAME) { it.getString(0) } ?: name, "$at")
    }

    private fun landDocument(at: Uri, name: String): LandedFile? {
        val tree = DocumentsContract.getTreeDocumentId(at)
        val beside = DocumentsContract.buildChildDocumentsUriUsingTree(at, tree)
        val names =
            resolver.query(beside, arrayOf(Document.COLUMN_DISPLAY_NAME), null, null)?.use { all ->
                List(all.count) { all.moveToNext().let { all.getString(0) } }
            }
        // Memory cards take two names for one that differ only in their capitals.
        if (names.orEmpty().any { it.equals(name, ignoreCase = true) }) return null
        val landed = DocumentsContract.renameDocument(resolver, at, name) ?: at
        return LandedFile(ask(landed, Document.COLUMN_DISPLAY_NAME) { it.getString(0) } ?: name, "$landed")
    }

    override fun discard(place: String) = asking {
        val at = Uri.parse(place)
        try {
            if (isOpen(at)) remove(at)
        } catch (_: FileNotFoundException) {
            // That is what was asked for.
        }
    }

    private fun remove(at: Uri) {
        if (at.isMedia()) resolver.delete(at, null) else DocumentsContract.deleteDocument(resolver, at)
    }

    override fun keep(places: List<String>) = asking {
        val (media, _) = places.map(Uri::parse).partition { it.isMedia() }
        val wanted = media.mapTo(HashSet(), ContentUris::parseId)
        // Without a leave to read what others have made the phone names nobody's but this app's own.
        val mine =
            Bundle().apply {
                putInt(MediaStore.QUERY_ARG_MATCH_PENDING, MediaStore.MATCH_ONLY)
            }
        val there =
            resolver.query(downloads, arrayOf(MediaStore.MediaColumns._ID), mine, null)?.use { all ->
                List(all.count) { all.moveToNext().let { all.getLong(0) } }
            }
        for (id in there.orEmpty()) {
            val at = ContentUris.withAppendedId(downloads, id)
            // One that nobody knows of is from an app that was ended between making it and writing that down.
            if (id in wanted) resolver.update(at, pending(), null, null) else resolver.delete(at, null)
        }
    }

    override fun source(reference: String): Int = asking { handOver(sources.open(reference)) }

    /** Called pending again, an entry has another seven days. */
    private fun pending() = ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 1) }

    private fun <T> ask(at: Uri, column: String, read: (android.database.Cursor) -> T): T? =
        resolver.query(at, arrayOf(column), Bundle().apply { putInt(MediaStore.QUERY_ARG_MATCH_PENDING, MediaStore.MATCH_INCLUDE) }, null)?.use {
            if (it.moveToFirst()) read(it) else null
        }

    companion object {
        /** From the top of the phone's shared storage. */
        const val FOLDER = "Download/Coy/"
        private const val MARK = "coy-"
        private const val PART = ".part"
        private const val ANYTHING = "application/octet-stream"

        /** The folder as other apps know it. An app may ask there whether a name is taken, also by a file that it may not read. */
        @Suppress("DEPRECATION")
        private fun shared() = File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS), "Coy")
    }
}

internal fun Uri.isMedia() = authority == MediaStore.AUTHORITY

/** What the phone says when something cannot be done, in the words of the library. */
private inline fun <T> asking(work: () -> T): T = try {
    work()
} catch (_: FileNotFoundException) {
    throw DrawerFailure.Gone()
} catch (failure: IOException) {
    throw if (failure.isFull()) DrawerFailure.Full() else DrawerFailure.Failed("$failure")
} catch (failure: RuntimeException) {
    // The providers of other apps throw what they like: a leave that was taken back, a state, an argument.
    throw if (failure.isFull()) DrawerFailure.Full() else DrawerFailure.Failed("$failure")
}

private fun Throwable.isFull() = generateSequence(this) { it.cause }.any { it is ErrnoException && it.errno == OsConstants.ENOSPC }
