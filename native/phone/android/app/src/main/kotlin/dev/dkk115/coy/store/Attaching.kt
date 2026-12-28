package dev.dkk115.coy.store

import android.content.ContentResolver
import android.net.Uri
import dev.dkk115.coy.core.Cores
import dev.dkk115.coy.core.FileAct
import dev.dkk115.coy.core.Handed
import dev.dkk115.coy.model.SessionRef
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.yield
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.util.UUID

/** What lies beside the words that are being written, for each conversation and for a new task. It outlives the app, as the words do. */
interface Attaching {
    val all: StateFlow<Map<Slot, List<Piece>>>

    /**
     * Puts pictures to a message: from the phone's picker, the camera, the keyboard or the clipboard. They are in [all] at once, in their order,
     * and each is copied in its turn. [brief]: the right to read them ends when this returns, as with what a keyboard hands over.
     */
    fun pictures(slot: Slot, at: List<Uri>, brief: Boolean = false)

    /**
     * Puts files to it that go into the folder of the work. In a conversation they are on their way at once; those of a new task wait until it
     * is sent. [metered]: the person was told that they go over mobile data.
     */
    fun files(slot: Slot, at: List<Uri>, metered: Boolean)

    /** Takes one out again, or all. What was on its way for this message alone is not sent any further. */
    fun drop(slot: Slot, id: String? = null)

    /** What was there goes out with the message that is sent now, and the field has nothing any more. */
    fun take(slot: Slot): List<Piece>

    /** A message that was taken back brings what it had. */
    fun giveBack(slot: Slot, pieces: List<Piece>)
}

internal class Attachments(
    folder: File,
    private val resolver: ContentResolver,
    private val cores: Cores,
    private val porter: Porter,
    private val outbox: Outbox,
    private val scope: CoroutineScope,
    private val disk: CoroutineDispatcher = Dispatchers.IO.limitedParallelism(1),
    private val photos: CoroutineDispatcher = Dispatchers.IO.limitedParallelism(1),
    private val uuid: () -> UUID = UUID::randomUUID,
) : Attaching {
    private val file = folder.resolve("pieces.json")
    private val copies = folder.resolve("attached")
    private val box = MutableStateFlow(read())
    override val all = box.asStateFlow()

    init {
        scope.launch {
            box.collect {
                // A crash may leave both records but must not remove the draft before the outbox has it.
                yield()
                keep()
            }
        }
        scope.launch {
            cores.files.collect { now ->
                box.update { all -> all.mapValues { (slot, pieces) -> if (slot is Slot.Talk) pieces.seen(now[slot.ref.computer]) else pieces } }
            }
        }
        porter.reserve(wanted().mapNotNullTo(HashSet()) { it.source })
        scope.launch {
            combine(box, outbox.all) { _, _ -> }.collect {
                // Do not look between take and send, or between takeBack and giveBack.
                yield()
                if (!outbox.saved()) return@collect
                val existing = withContext(disk) { copies.listFiles().orEmpty() }
                val wanted = wanted()
                porter.reserve(wanted.mapNotNullTo(HashSet()) { it.source })
                val keep = wanted.mapNotNullTo(HashSet()) { it.inside?.path }
                val gone = existing.filter { it.path !in keep && it.path.removeSuffix(".part") !in keep }
                if (gone.isNotEmpty()) withContext(disk) { gone.forEach(File::delete) }
            }
        }
    }

    private fun wanted(): List<Piece> {
        val queued = outbox.all.value.filter { it.state != Outgoing.State.Arrived }.flatMap { it.files }
        return (box.value.values.flatten() + queued).filter { it.inside?.state != Inside.State.TooLarge && it.inside?.state != Inside.State.Unreadable }
    }

    override fun pictures(slot: Slot, at: List<Uri>, brief: Boolean) {
        val next =
            at.map {
                val id = uuid().toString()
                Piece(id, "", inside = Inside(copies.resolve(id).path, ""))
            }
        giveBack(slot, next)
        val preparing = box.value[slot].orEmpty().filter { it.inside?.state == Inside.State.Preparing }.mapTo(HashSet()) { it.id }
        for ((uri, piece) in at.zip(next)) {
            if (piece.id !in preparing) continue
            // Compose keeps InputContentInfo in the payload, not in the Uri that outlives the callback.
            val opened = if (brief) resolver.openPicture(uri) else null
            scope.launch {
                val ready = withContext(photos) { resolver.prepare(piece, uri, if (brief) opened else resolver.openPicture(uri)) }
                change(slot, ready)
                outbox.prepared(ready)
                if (wanted().none { it.id == piece.id && it.inside?.state == Inside.State.Ready }) {
                    withContext(disk) { copies.resolve(piece.id).delete() }
                }
            }
        }
    }

    private fun change(slot: Slot, piece: Piece) = box.update { all ->
        val list = all[slot].orEmpty()
        if (list.none { it.id == piece.id }) all else all + (slot to list.updated(piece))
    }

    override fun files(slot: Slot, at: List<Uri>, metered: Boolean) {
        if (slot is Slot.Talk) {
            send(Destination(slot.ref.computer, slot.ref), at, emptyMap(), "", false, metered)
        } else {
            val pieces = at.map { porter.picked(it, metered) }
            giveBack(slot, pieces)
            porter.reserve(wanted().mapNotNullTo(HashSet()) { it.source })
            scope.launch {
                for ((uri, piece) in at.zip(pieces)) {
                    val name = porter.nameOf(uri)
                    change(slot, piece.copy(name = name))
                }
            }
        }
    }

    fun send(to: Destination, files: List<Uri>, names: Map<Uri, Handed>, words: String, share: Boolean, metered: Boolean) {
        val sent = if (files.isEmpty()) emptyList() else porter.send(to, files, names, share, metered)
        val talk = to.session ?: return
        if (words.isNotBlank()) outbox.send(talk, words.trim(), sent) else giveBack(Slot.Talk(talk), sent)
    }

    override fun giveBack(slot: Slot, pieces: List<Piece>) {
        if (pieces.isEmpty()) return
        box.update { all ->
            val list = (all[slot].orEmpty() + pieces).distinctBy { it.id }.limited()
            val seen = if (slot is Slot.Talk) list.seen(cores.files.value[slot.ref.computer]) else list
            all + (slot to seen)
        }
    }

    override fun take(slot: Slot): List<Piece> = remove(slot, null)

    override fun drop(slot: Slot, id: String?) {
        val gone = remove(slot, id)
        if (slot is Slot.Talk) {
            val moving = gone.filter { it.inside == null && !it.landed }
            porter.act(moving.map { it.ref(slot.ref) }, FileAct.Cancel)
        }
    }

    private fun remove(slot: Slot, id: String?): List<Piece> {
        val before = box.value[slot].orEmpty()
        val (gone, left) = before.partition { id == null || it.id == id }
        box.update { all -> if (left.isEmpty()) all - slot else all + (slot to left) }
        return gone
    }

    fun drop(ids: Set<String>) = box.update { all ->
        all.mapValues { (_, pieces) -> pieces.filter { it.id !in ids } }.filterValues { it.isNotEmpty() }
    }

    fun forget(computer: String) = box.update { all -> all.filterKeys { it !is Slot.Talk || it.ref.computer != computer } }

    private fun read(): Map<Slot, List<Piece>> = try {
        // The first write upgrades conversation-only entries in place. A task has no computer or session yet.
        val rows = if (file.exists()) JSONArray(file.readText()) else JSONArray()
        val sent = outbox.all.value.flatMap { it.files }.mapTo(HashSet()) { it.id }
        List(rows.length()) { rows.getJSONObject(it) }
            .associate { row ->
                val slot = if (row.optBoolean("task")) Slot.Task else Slot.Talk(SessionRef(row.getString("computer"), row.getString("session")))
                slot to row.getJSONArray("files").pieces().filter { it.id !in sent }
            }.filterValues { it.isNotEmpty() }
    } catch (_: IOException) {
        emptyMap()
    } catch (_: JSONException) {
        emptyMap()
    }

    /** The outbox must have what the draft gave away before the draft can forget it. */
    suspend fun keep(): Boolean {
        val slots = box.value
        return outbox.saved() && withContext(disk) { write(slots) }
    }

    private fun write(all: Map<Slot, List<Piece>>): Boolean {
        val rows =
            all.map { (slot, pieces) ->
                val row = JSONObject().put("task", slot == Slot.Task).put("files", pieces.json())
                if (slot is Slot.Talk) row.put("computer", slot.ref.computer).put("session", slot.ref.session)
                row
            }
        return try {
            if (rows.isEmpty()) {
                !file.exists() || file.delete()
            } else {
                file.replaceWith(JSONArray(rows).toString())
                true
            }
        } catch (_: IOException) {
            false
        }
    }
}
