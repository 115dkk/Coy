package dev.dkk115.coy.store

import android.content.ContentResolver
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.media.ExifInterface
import android.net.Uri
import android.provider.OpenableColumns
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter

internal const val MOST_PICTURES = 8
internal const val PICTURE_BYTES = 4_000_000L
internal const val TOTAL_BYTES = 22_000_000L
private const val LONG_SIDE = 4096
private val date = DateTimeFormatter.ofPattern("yyyyMMdd-HHmmss")

private fun String?.photoName(mime: String): String {
    val ending = if (mime == "image/jpeg") "jpg" else mime.substringAfter('/')
    val name = orEmpty().substringAfterLast('/').substringAfterLast('\\').filterNot(Char::isISOControl).trim()
    val stem = name.substringBeforeLast('.').trim('.', ' ').take(120).ifBlank { "photo-${LocalDateTime.now().format(date)}" }
    return "$stem.$ending"
}

internal fun ContentResolver.openPicture(uri: Uri): InputStream? = try {
    openInputStream(uri)
} catch (_: IOException) {
    null
} catch (_: RuntimeException) {
    null
}

private fun ContentResolver.nameOf(uri: Uri): String? = try {
    query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
        if (it.moveToFirst()) it.getString(it.getColumnIndexOrThrow(OpenableColumns.DISPLAY_NAME)) else null
    }
} catch (_: RuntimeException) {
    null
}

/** ImageDecoder identifies the bytes, not the provider's declared type, and applies EXIF before returning the bitmap. */
internal fun ContentResolver.prepare(piece: Piece, uri: Uri, stream: InputStream?): Piece {
    val inside = requireNotNull(piece.inside)
    val target = File(inside.path)
    val raw = File(target.parentFile, "${piece.id}.part")
    var name: String? = null
    val mime =
        try {
            if (stream == null) throw IOException()
            stream.use { copy(it, raw) }
            name = nameOf(uri)
            convert(raw, target)
        } catch (_: TooBig) {
            null
        } catch (_: IOException) {
            ""
        } catch (_: RuntimeException) {
            ""
        } finally {
            raw.delete()
        }
    val state =
        when (mime) {
            null -> Inside.State.TooLarge
            "" -> Inside.State.Unreadable
            else -> Inside.State.Ready
        }
    if (state != Inside.State.Ready) target.delete()
    return piece.copy(name = name.photoName(mime?.ifEmpty { null } ?: "image/jpeg"), inside = Inside(inside.path, mime.orEmpty(), state, target.length()))
}

private class TooBig : IOException()

private fun copy(input: InputStream, raw: File) {
    raw.parentFile?.mkdirs()
    val reserve = minOf(1L shl 30, raw.parentFile!!.totalSpace / 20)
    raw.outputStream().use { out ->
        val buffer = ByteArray(64 * 1024)
        var copied = 0L
        while (true) {
            val n = input.read(buffer)
            if (n < 0) break
            if (copied % (1L shl 20) < buffer.size && raw.usableSpace <= reserve) throw TooBig()
            copied += n
            if (copied > 256L * 1024 * 1024) throw TooBig()
            out.write(buffer, 0, n)
        }
    }
}

private val supported = setOf("image/jpeg", "image/png", "image/webp", "image/gif")

/** A photo taken upright often lies on its side and says so beside its pixels. Not every model looks there, so it is sent as it is seen. */
@Suppress("ExifInterface") // Every Android that the app runs on reads this from all formats that are sent.
private fun isTurned(raw: File): Boolean = try {
    ExifInterface(raw).getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL) > ExifInterface.ORIENTATION_NORMAL
} catch (_: IOException) {
    false
}

private fun convert(raw: File, target: File): String {
    val source = ImageDecoder.createSource(raw)
    val turned = isTurned(raw)
    for (side in listOf(LONG_SIDE, LONG_SIDE / 2)) {
        var original: String? = null
        val bitmap =
            ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
                val width = info.size.width
                val height = info.size.height
                val longer = maxOf(width, height)
                decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                if (info.mimeType in supported && raw.length() <= PICTURE_BYTES && longer <= LONG_SIDE && !turned) {
                    original = info.mimeType
                    decoder.setTargetSize(1, 1)
                } else {
                    if (info.isAnimated) throw TooBig()
                    if (longer > side) {
                        fun fit(n: Int) = (n.toLong() * side / longer).toInt().coerceAtLeast(1)
                        decoder.setTargetSize(fit(width), fit(height))
                    }
                }
            }
        try {
            original?.let {
                if (!raw.renameTo(target)) throw IOException()
                return it
            }
            val alpha = bitmap.hasAlpha()
            val format = if (alpha) Bitmap.CompressFormat.PNG else Bitmap.CompressFormat.JPEG
            val qualities = if (alpha || side < LONG_SIDE) listOf(80) else listOf(90, 80)
            for (quality in qualities) {
                target.outputStream().use { if (!bitmap.compress(format, quality, it)) throw IOException() }
                if (target.length() <= PICTURE_BYTES) return if (alpha) "image/png" else "image/jpeg"
            }
        } finally {
            bitmap.recycle()
        }
    }
    throw TooBig()
}
