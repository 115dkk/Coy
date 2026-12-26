package dev.dkk115.coy.store

import dev.dkk115.coy.model.FileRef
import dev.dkk115.coy.model.Parcels
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.Stage
import org.json.JSONArray
import org.json.JSONObject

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
data class Piece(
    val id: String,
    val name: String,
    val landed: Boolean = false,
    val inside: Inside? = null,
    val source: String? = null,
    val metered: Boolean = false,
)

/** The copy of a picture. [path]: where it lies once it is [State.Ready]; until then nothing can be shown of it. */
data class Inside(val path: String, val mime: String, val state: State = State.Preparing, val bytes: Long = 0) {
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
        val file = if (piece.landed || piece.inside != null) null else files.all.find { it.ref.id == piece.id }
        if (file == null) piece else piece.copy(name = file.name, landed = file.stage == Stage.Done)
    }
}

/** More names than this tell an agent nothing that a look into the folder does not. */
private const val NAMED = 20

/** The message as the agent gets it: the files lie in the folder that it works in, and are named by the way from there. */
fun textWith(text: String, pieces: List<Piece>): String {
    val files = pieces.filter { it.inside == null }
    if (files.isEmpty()) return text
    val names =
        files.take(NAMED).map { piece ->
            val mark = if ('`' in piece.name) "``" else "`"
            "$mark./${piece.name}$mark"
        }
    val more = listOfNotNull("… +${files.size - NAMED}".takeIf { files.size > NAMED })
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

internal fun List<Piece>.json() = JSONArray(
    map { piece ->
        val row = JSONObject().put("id", piece.id).put("name", piece.name).put("landed", piece.landed)
        if (piece.source != null) row.put("source", piece.source).put("metered", piece.metered)
        piece.inside?.let { row.put("path", it.path).put("mime", it.mime).put("state", it.state.name).put("bytes", it.bytes) }
        row
    },
)

internal fun JSONArray.pieces(): List<Piece> = List(length()) { index ->
    val row = getJSONObject(index)
    val picture =
        if (row.has("path")) {
            val state = Inside.State.entries.find { it.name == row.optString("state") }
            // A stream does not survive a restart. A partial copy must never be sent.
            val restored = state?.takeUnless { it == Inside.State.Preparing } ?: Inside.State.Unreadable
            Inside(row.getString("path"), row.getString("mime"), restored, row.optLong("bytes", 0))
        } else {
            null
        }
    Piece(row.getString("id"), row.getString("name"), row.getBoolean("landed"), picture, row.optString("source").ifEmpty { null }, row.optBoolean("metered"))
}

fun Piece.ref(session: SessionRef) = FileRef(session.computer, id)

internal fun List<Piece>.limited(): List<Piece> {
    var left = TOTAL_BYTES
    var count = 0
    return map { piece ->
        val picture = piece.inside
        if (picture == null || picture.state == Inside.State.Unreadable || picture.state == Inside.State.TooLarge) {
            piece
        } else if (++count > MOST_PICTURES || picture.bytes > left) {
            piece.copy(inside = picture.copy(state = Inside.State.TooLarge))
        } else {
            left -= picture.bytes
            piece
        }
    }
}

internal fun List<Piece>.updated(piece: Piece) = map { if (it.id == piece.id) piece else it }.limited()
