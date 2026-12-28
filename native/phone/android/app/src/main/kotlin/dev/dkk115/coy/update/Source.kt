package dev.dkk115.coy.update

import dev.dkk115.coy.BuildConfig
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import org.json.JSONArray
import org.json.JSONException
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URI
import java.net.URISyntaxException
import java.util.concurrent.atomic.AtomicReference

private const val LIST = "https://api.github.com/repos/115dkk/Coy/releases?per_page=30"

internal class Unanswered(val why: Unknown) : Exception()
internal class Failed(val why: Trouble) : Exception()

internal fun interface Room {
    fun available(): Long
}

/** The lab puts its server at the phone's end of an adb reverse connection. */
class Source(val list: String = LIST) {
    internal val standIn = BuildConfig.DEBUG && list != LIST
    private val origin = runCatching { URI(list) }.getOrNull()

    internal fun allows(address: String): Boolean {
        val uri =
            try {
                URI(address)
            } catch (_: URISyntaxException) {
                return false
            }
        val host = uri.host?.lowercase() ?: return false
        if (uri.rawUserInfo != null || '\\' in address) return false
        if (standIn && origin?.host == host) {
            return uri.scheme == "https" || (host == "127.0.0.1" && origin.scheme == "http" && uri.scheme == "http")
        }
        return uri.scheme == "https" && (host == "github.com" || host.endsWith(".github.com") || host.endsWith(".githubusercontent.com"))
    }

    // Cancelling a coroutine alone does not wake a blocked read. Take this particular connection, not the one of the next press.
    private val transfer = AtomicReference<HttpURLConnection?>()

    internal fun interrupt(): (() -> Unit)? = transfer.getAndSet(null)?.let { it::disconnect }

    private fun <T> get(address: String, offset: Long? = null, read: (HttpURLConnection, Int) -> T): T {
        var next = address
        for (hop in 0..5) {
            if (!allows(next)) throw Failed(Trouble.Refused)
            val uri = URI(next)
            val connection = uri.toURL().openConnection() as HttpURLConnection
            try {
                connection.instanceFollowRedirects = false
                connection.connectTimeout = 15_000
                connection.readTimeout = 20_000
                connection.useCaches = false
                connection.setRequestProperty("User-Agent", "Coy")
                if (offset == null) {
                    connection.setRequestProperty("Accept", "application/vnd.github+json")
                } else {
                    connection.setRequestProperty("Accept", "application/octet-stream")
                    connection.setRequestProperty("Accept-Encoding", "identity")
                    if (offset > 0) connection.setRequestProperty("Range", "bytes=$offset-")
                    transfer.set(connection)
                }
                when (val code = connection.responseCode) {
                    301, 302, 303, 307, 308 -> {
                        val location = connection.getHeaderField("Location") ?: throw Failed(Trouble.Refused)
                        next = uri.resolve(location).toString()
                    }

                    else -> {
                        return read(connection, code)
                    }
                }
            } finally {
                transfer.compareAndSet(connection, null)
                connection.disconnect()
            }
        }
        throw Failed(Trouble.Refused)
    }

    internal fun ask(installed: Version): Offer? = try {
        get(list) { connection, code ->
            when (code) {
                403, 429 -> {
                    throw Unanswered(Unknown.Limited)
                }

                200 -> {
                    val answer = connection.inputStream.bufferedReader().use { it.readText() }
                    newest(JSONArray(answer), installed, this)
                }

                else -> {
                    throw Unanswered(Unknown.Unreadable)
                }
            }
        }
    } catch (_: IOException) {
        throw Unanswered(Unknown.Offline)
    } catch (_: JSONException) {
        throw Unanswered(Unknown.Unreadable)
    } catch (_: Failed) {
        throw Unanswered(Unknown.Unreadable)
    } catch (_: IllegalArgumentException) {
        throw Unanswered(Unknown.Unreadable)
    }

    internal suspend fun fetch(offer: Offer, file: File, room: Room, progress: (Long) -> Unit) {
        val work = currentCoroutineContext()
        val offset = file.length()
        if (offset >= offer.size) return
        if (room.available() < offer.size - offset) throw Failed(Trouble.NoRoom)
        var last = System.nanoTime()
        try {
            get(offer.address, offset) { connection, code ->
                work.ensureActive()
                val append =
                    when (code) {
                        200 -> {
                            false
                        }

                        206 -> {
                            val range = "bytes $offset-${offer.size - 1}/${offer.size}"
                            if (connection.getHeaderField("Content-Range") != range) throw Failed(Trouble.Damaged)
                            true
                        }

                        416 -> {
                            throw Failed(Trouble.Damaged)
                        }

                        else -> {
                            throw Failed(Trouble.Refused)
                        }
                    }
                var come = if (append) offset else 0L
                val length = connection.contentLengthLong
                if (length >= 0 && length != offer.size - come) throw Failed(Trouble.Damaged)
                connection.inputStream.use { input ->
                    FileOutputStream(file, append).use { output ->
                        val bytes = ByteArray(64 * 1024)
                        while (true) {
                            work.ensureActive()
                            val n = input.read(bytes)
                            work.ensureActive()
                            if (n < 0) break
                            if (n > offer.size - come) throw Failed(Trouble.Damaged)
                            output.write(bytes, 0, n)
                            come += n
                            val now = System.nanoTime()
                            if (now - last >= 100_000_000) {
                                last = now
                                progress(come)
                            }
                        }
                    }
                }
                // Some readers give EOF instead of throwing when the connection breaks before Content-Length.
                if (length >= 0 && come < offer.size) throw Failed(Trouble.Offline)
                if (come != offer.size) throw Failed(Trouble.Damaged)
            }
        } catch (failure: Failed) {
            work.ensureActive()
            if (failure.why == Trouble.Damaged) file.delete()
            throw failure
        } catch (failure: IOException) {
            work.ensureActive()
            throw Failed(if (failure.noRoom()) Trouble.NoRoom else Trouble.Offline)
        }
    }
}

internal fun IOException.noRoom() = message.orEmpty().let { "ENOSPC" in it || "No space left" in it }
