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
    private val fields = ConcurrentHashMap<String, TextFieldState>()
    private val written = ConcurrentHashMap<String, String>()

    /** The field for a message to a session. */
    fun message(ref: SessionRef): TextFieldState = field("message\n${ref.computer}\n${ref.session}")

    /** The field for a new task. */
    fun task(): TextFieldState = field("task")

    /** The field for an answer in the person's own words to the question at [place] of a request. */
    fun answer(ref: RequestRef, place: Int): TextFieldState = field("answer\n${ref.computer}\n${ref.id}\n$place")

    /** Puts [text] back into the field of [ref], before what was typed there meanwhile. */
    fun giveBack(ref: SessionRef, text: String) = message(ref).giveBack(text)

    /** Writes at once what is not on disk yet: the app leaves the screen. */
    fun keep() = fields.forEach { (key, field) -> write(key, field.text.toString()) }

    @OptIn(FlowPreview::class)
    private fun field(key: String): TextFieldState = fields.getOrPut(key) {
        val before = read(key)
        written[key] = before
        TextFieldState(before).also { field ->
            snapshotFlow { field.text.toString() }
                .debounce(PAUSE)
                .onEach { write(key, it) }
                .flowOn(disk)
                .launchIn(scope)
        }
    }

    private fun file(key: String): File {
        val name = MessageDigest.getInstance("SHA-256").digest(key.toByteArray()).joinToString("") { "%02x".format(it) }
        return File(folder, "$name.txt")
    }

    private fun read(key: String): String = try {
        file(key).takeIf { it.exists() }?.readText().orEmpty()
    } catch (_: IOException) {
        ""
    }

    @Synchronized
    private fun write(key: String, text: String) {
        if (written[key] == text) return
        val file = file(key)
        try {
            if (text.isEmpty()) file.delete() else file.replaceWith(text)
            written[key] = text
        } catch (_: IOException) {
            // The disk is full. The text is still in the field, and the next change tries again.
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
