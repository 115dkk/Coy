package dev.dkk115.coy.store

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.snapshotFlow
import dev.dkk115.coy.model.RequestRef
import dev.dkk115.coy.model.SessionRef
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.FlowPreview
import kotlinx.coroutines.flow.debounce
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.launch
import java.io.File
import java.io.IOException
import java.security.MessageDigest
import java.util.concurrent.ConcurrentHashMap
import kotlin.time.Duration.Companion.milliseconds

/**
 * What was typed and not sent, on disk within a moment of the last key: the system may end the app without a word while the person looks
 * something up elsewhere. Each field has one state that all screens share, so a screen that is made anew has nothing to restore.
 */
class Drafts(private val folder: File, private val scope: CoroutineScope, private val disk: CoroutineDispatcher = Dispatchers.IO.limitedParallelism(1)) {
    private val fields = ConcurrentHashMap<Key, TextFieldState>()
    private val written = ConcurrentHashMap<Key, String>()

    /** The field for a message to a session. */
    fun message(ref: SessionRef): TextFieldState = field("message\n${ref.session}", ref.computer)

    /** A question beside a task never goes in the field for its agent. */
    fun sideChat(ref: SessionRef): TextFieldState = field("sideChat\n${ref.session}", ref.computer)

    /** The field for a new task. */
    fun task(): TextFieldState = field("task")

    /** The field for an answer in the person's own words to the question at [place] of a request. */
    fun answer(ref: RequestRef, place: Int): TextFieldState = field("answer\n${ref.id}\n$place", ref.computer)

    /** Puts [text] back into the field of [ref], before what was typed there meanwhile. */
    fun giveBack(ref: SessionRef, text: String) = message(ref).giveBack(text)

    /** Writes at once what is not on disk yet: the app leaves the screen. */
    fun keep(): Boolean {
        var saved = true
        fields.keys.forEach { if (!write(it)) saved = false }
        return saved
    }

    /** Everything that was written for a computer goes with it. */
    fun forget(computer: String) {
        fields.keys.filter { it.computer == computer }.forEach { fields.remove(it)?.clearText() }
        scope.launch(disk) {
            written.keys.filter { it.computer == computer }.forEach { written.remove(it) }
            File(folder, computer.hashed()).deleteRecursively()
        }
    }

    /** Null as the computer: a new task may go to any. */
    private data class Key(val name: String, val computer: String?)

    private fun field(name: String, computer: String? = null): TextFieldState = field(Key(name, computer))

    @OptIn(FlowPreview::class)
    private fun field(key: Key): TextFieldState = fields.getOrPut(key) {
        val before = read(key)
        written[key] = before
        TextFieldState(before).also { field ->
            snapshotFlow { field.text.toString() }
                .debounce(PAUSE)
                .onEach { write(key) }
                .flowOn(disk)
                .launchIn(scope)
        }
    }

    /** What a computer calls its sessions is no name for a file. */
    private fun String.hashed() = MessageDigest.getInstance("SHA-256").digest(toByteArray()).joinToString("") { "%02x".format(it) }

    private fun file(key: Key) = File(key.computer?.let { File(folder, it.hashed()) } ?: folder, "${key.name.hashed()}.txt")

    private fun read(key: Key): String = try {
        file(key).takeIf { it.exists() }?.readText().orEmpty()
    } catch (_: IOException) {
        ""
    }

    /** Writes what is in the field now. What a caller has read there before may be older than what is on disk already. */
    @Synchronized
    private fun write(key: Key): Boolean {
        // The field of a computer that is gone still has its last word to say.
        val text = fields[key]?.text?.toString() ?: return true
        if (written[key] == text) return true
        val file = file(key)
        return try {
            if (text.isEmpty()) {
                if (file.exists() && !file.delete()) return false
            } else {
                file.replaceWith(text)
            }
            written[key] = text
            true
        } catch (_: IOException) {
            // The disk is full. The text is still in the field, and the next change tries again.
            false
        }
    }

    private companion object {
        val PAUSE = 200.milliseconds
    }
}

fun TextFieldState.giveBack(text: String) {
    val typed = this.text.toString()
    setTextAndPlaceCursorAtEnd(if (typed.isBlank()) text else "$text\n\n$typed")
}

/** Puts [text] behind what was typed. */
fun TextFieldState.add(text: String) {
    val typed = this.text.toString()
    setTextAndPlaceCursorAtEnd(if (typed.isBlank()) text else "${typed.trimEnd()}\n\n$text")
}

/** What is in the field, which is empty afterwards. */
fun TextFieldState.take(): String = text.toString().also { clearText() }

/** Replaces the file as a whole: whoever is stopped in the middle leaves the old one. */
internal fun File.replaceWith(text: String) {
    parentFile?.mkdirs()
    val next = File(parentFile, "$name.new")
    next.outputStream().use {
        it.write(text.toByteArray())
        it.fd.sync()
    }
    if (!next.renameTo(this)) throw IOException("cannot replace $name")
}
