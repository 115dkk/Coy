package dev.dkk115.coy.store

import dev.dkk115.coy.model.FileRef
import dev.dkk115.coy.model.Parcels
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.Stage
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import java.io.File
import java.io.IOException

/** What the person is writing: a message to a conversation, or a new task, which has none yet. */
sealed interface Slot {
    data class Talk(val ref: SessionRef) : Slot

    data object Task : Slot
}

/**
 * Something that goes with a message besides its words. There are two kinds. A picture has a copy [inside] the app's own folder and goes within
 * the message, so that the model sees it. Any other file is a transfer by the [id], and lands in the folder that the agent works in; the
 * message names it there. [name]: what it is called where it [landed], and what it was sent as before; empty until the app that has the file
 * has said it.
 */
data class Piece(val id: String, val name: String, val landed: Boolean = false, val inside: Inside? = null)

/** The copy of a picture. [path]: where it lies once it is [State.Ready]; until then nothing can be shown of it. */
data class Inside(val path: String, val mime: String, val state: State = State.Preparing) {
    enum class State {
        /** It is copied, and made smaller or turned into another format where it has to be. */
        Preparing,
        Ready,

        /** The app that has it did not give it, or it is no picture. */
        Unreadable,

        /** It stays too large for a message, or the message has as much as it can carry. */
        TooLarge,
    }
}

/** The pieces after another look at the files. What has landed is known for good: the computer forgets old transfers some day. */
fun List<Piece>.seen(files: Parcels?): List<Piece> = if (files == null || all { it.landed }) {
    this
} else {
    map { piece ->
        val file = if (piece.landed) null else files.all.find { it.ref.id == piece.id }
        if (file == null) piece else piece.copy(name = file.name, landed = file.stage == Stage.Done)
    }
}

/** More names than this tell an agent nothing that a look into the folder does not. */
private const val NAMED = 20

/** The message as the agent gets it: the files lie in the folder that it works in, and are named by the way from there. */
fun textWith(text: String, pieces: List<Piece>): String {
    if (pieces.isEmpty()) return text
    val names =
        pieces.take(NAMED).map { piece ->
            val mark = if ('`' in piece.name) "``" else "`"
            "$mark./${piece.name}$mark"
        }
    val more = listOfNotNull("… +${pieces.size - NAMED}".takeIf { pieces.size > NAMED })
    return (listOfNotNull(text.ifBlank { null }?.plus("\n")) + names + more).joinToString("\n")
}

/** The lines by which [textWith] names files. A name that has a backtick stands between two of them. */
private const val NAME = "(?:`\\./[^`\\n]+`|``\\./[^\\n]*`[^\\n]*``)"
private val NAMES = Regex("(?:^|\\n\\n)($NAME(?:\\n$NAME)*)(?:\\n… (\\+\\d+))?(?=\\n|$)")

/**
 * A message as the person wrote it, without the lines at its end by which [textWith] has named its files to the agent, and the names of those.
 * How many more there are than it named is an entry like them, `+3`. [several]: messages that waited went to the agent as one, and the files
 * of each stand behind its own words.
 */
fun namedIn(text: String, several: Boolean = false): Pair<String, List<String>> {
    val found = NAMES.findAll(text).filter { several || it.range.last == text.lastIndex }.toList()
    if (found.isEmpty()) return text to emptyList()
    val names =
        found.flatMap { all ->
            val (named, more) = all.destructured
            val marks = { line: String -> if (line.startsWith("``")) 2 else 1 }
            named.lines().map { it.drop(marks(it)).dropLast(marks(it)).removePrefix("./") } + listOfNotNull(more.ifEmpty { null })
        }
    val words = found.asReversed().fold(text) { left, all -> left.removeRange(all.range) }
    return words.trim() to names
}

/** The files that belong to the message being written in each conversation, on disk like the words of it ([Drafts]). */
class Pieces(
    private val file: File,
    files: StateFlow<Map<String, Parcels>>,
    private val scope: CoroutineScope,
    private val disk: CoroutineDispatcher = Dispatchers.IO.limitedParallelism(1),
) {
    private val box = MutableStateFlow(read())
    val all: StateFlow<Map<SessionRef, List<Piece>>> = box.asStateFlow()

    init {
        scope.launch { box.collect { withContext(disk) { write(it) } } }
        scope.launch {
            files.collect { now ->
                box.update { all -> if (all.isEmpty()) all else all.mapValues { (ref, pieces) -> pieces.seen(now[ref.computer]) } }
            }
        }
    }

    fun of(ref: SessionRef): List<Piece> = box.value[ref].orEmpty()

    fun add(ref: SessionRef, pieces: List<Piece>) = box.update { all -> all + (ref to (all[ref].orEmpty() + pieces).distinctBy { it.id }) }

    /** Answers what was taken out. */
    fun drop(ref: SessionRef, id: String? = null): List<Piece> {
        var gone = emptyList<Piece>()
        box.update { all ->
            gone = all[ref].orEmpty().filter { id == null || it.id == id }
            val left = all[ref].orEmpty() - gone.toSet()
            if (left.isEmpty()) all - ref else all + (ref to left)
        }
        return gone
    }

    /** These are not wanted any more, whichever message they belong to. */
    fun drop(ids: Set<String>) = box.update { all ->
        if (ids.isEmpty()) all else all.mapValues { (_, pieces) -> pieces.filter { it.id !in ids } }.filterValues { it.isNotEmpty() }
    }

    fun forget(computer: String) = box.update { all -> all.filterKeys { it.computer != computer } }

    private fun read(): Map<SessionRef, List<Piece>> = try {
        if (file.exists()) {
            val all = JSONArray(file.readText())
            List(all.length()) { all.getJSONObject(it) }.associate {
                SessionRef(it.getString("computer"), it.getString("session")) to
                    it.getJSONArray("files").pieces()
            }
        } else {
            emptyMap()
        }
    } catch (_: IOException) {
        emptyMap()
    } catch (_: JSONException) {
        emptyMap()
    }

    private fun write(all: Map<SessionRef, List<Piece>>) {
        val text = JSONArray(all.map { (ref, pieces) -> JSONObject().put("computer", ref.computer).put("session", ref.session).put("files", pieces.json()) })
        try {
            if (all.isEmpty()) file.delete() else file.replaceWith(text.toString())
        } catch (_: IOException) {
            // The disk is full. The files themselves go on.
        }
    }
}

internal fun List<Piece>.json() = JSONArray(map { JSONObject().put("id", it.id).put("name", it.name).put("landed", it.landed) })

internal fun JSONArray.pieces(): List<Piece> = List(length()) {
    getJSONObject(it)
}.map { Piece(it.getString("id"), it.getString("name"), it.getBoolean("landed")) }

fun Piece.ref(session: SessionRef) = FileRef(session.computer, id)
