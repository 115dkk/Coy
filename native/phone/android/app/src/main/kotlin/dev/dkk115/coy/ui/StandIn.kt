package dev.dkk115.coy.ui

import android.net.Uri
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.core.Cores
import dev.dkk115.coy.core.FileAct
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.store.Attaching
import dev.dkk115.coy.store.Destination
import dev.dkk115.coy.store.Inside
import dev.dkk115.coy.store.Piece
import dev.dkk115.coy.store.Slot
import dev.dkk115.coy.store.ref
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import java.io.IOException
import java.util.UUID
import java.util.WeakHashMap

// This file goes once the app and its connections have these two themselves.

/** What lies at the field for a message. */
internal val CoyApp.attaching: Attaching get() = StandIn.of(this)

/** The small picture that a computer has under [reference]. */
@Suppress("UnusedReceiverParameter", "UNUSED_PARAMETER")
internal suspend fun Cores.thumbnail(computer: String, reference: String): ByteArray? = null

/** Files of a conversation go as they do today. All else is in memory, and a picture is ready at once. */
private class StandIn(private val app: CoyApp) : Attaching {
    private val own = MutableStateFlow(emptyMap<Slot, List<Piece>>())

    private fun joined(talks: Map<SessionRef, List<Piece>>, own: Map<Slot, List<Piece>>): Map<Slot, List<Piece>> =
        (talks.keys.map { Slot.Talk(it) } + own.keys).distinct().associateWith { slot ->
            own[slot].orEmpty() + (slot as? Slot.Talk)?.let { talks[it.ref] }.orEmpty()
        }

    override val all: StateFlow<Map<Slot, List<Piece>>> =
        combine(app.pieces.all, own, ::joined)
            .stateIn(app.scope, SharingStarted.Eagerly, joined(app.pieces.all.value, own.value))

    private fun put(slot: Slot, pieces: List<Piece>) = own.update { it + (slot to it[slot].orEmpty() + pieces) }

    override fun pictures(slot: Slot, at: List<Uri>, brief: Boolean) = put(slot, at.map(::copied))

    private fun copied(at: Uri): Piece {
        val id = UUID.randomUUID().toString()
        val copy = app.filesDir.resolve("attached/$id").also { it.parentFile?.mkdirs() }
        val there =
            try {
                app.contentResolver.openInputStream(at)?.use { from -> copy.outputStream().use(from::copyTo) } != null
            } catch (_: IOException) {
                false
            } catch (_: SecurityException) {
                false
            }
        val state = if (there) Inside.State.Ready else Inside.State.Unreadable
        // As if it had landed: the outbox of today waits for all else.
        return Piece(id, at.lastPathSegment.orEmpty(), landed = true, Inside(copy.path, "image/*", state))
    }

    override fun files(slot: Slot, at: List<Uri>, metered: Boolean) = when (slot) {
        is Slot.Talk -> app.send(Destination(slot.ref.computer, slot.ref), at, emptyMap(), "", share = false, metered)
        Slot.Task -> put(slot, at.map { Piece(UUID.randomUUID().toString(), it.lastPathSegment.orEmpty()) })
    }

    override fun drop(slot: Slot, id: String?) {
        own.update { all -> all + (slot to all[slot].orEmpty().filter { id != null && it.id != id }) }
        if (slot is Slot.Talk) app.porter.act(app.pieces.drop(slot.ref, id).filter { !it.landed }.map { it.ref(slot.ref) }, FileAct.Cancel)
    }

    override fun take(slot: Slot): List<Piece> {
        val mine = own.value[slot].orEmpty()
        own.update { it - slot }
        return mine + (slot as? Slot.Talk)?.let { app.pieces.drop(it.ref) }.orEmpty()
    }

    override fun giveBack(slot: Slot, pieces: List<Piece>) {
        val (inside, files) = pieces.partition { it.inside != null || slot == Slot.Task }
        put(slot, inside)
        if (slot is Slot.Talk) app.pieces.add(slot.ref, files)
    }

    companion object {
        private val all = WeakHashMap<CoyApp, StandIn>()

        fun of(app: CoyApp) = all.getOrPut(app) { StandIn(app) }
    }
}
