package dev.dkk115.coy.ui

import android.content.Context
import android.net.Uri
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.core.RefusedException
import dev.dkk115.coy.model.Branch
import dev.dkk115.coy.model.GoingBack
import dev.dkk115.coy.model.Net
import dev.dkk115.coy.model.PendingUndo
import dev.dkk115.coy.model.Returned
import dev.dkk115.coy.model.Say
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.Told
import dev.dkk115.coy.model.WayBack
import dev.dkk115.coy.model.WentBack
import dev.dkk115.coy.store.Destination
import dev.dkk115.coy.store.Slot
import dev.dkk115.coy.store.giveBack
import dev.dkk115.coy.store.randomId
import dev.dkk115.coy.ui.conversation.ReturnActions
import dev.dkk115.coy.ui.conversation.ReturnAsked
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** What the person does with the messages of [ref] that they have sent. [open]: shows another conversation. */
@Stable
internal class Returning(private val app: CoyApp, private val ref: SessionRef, private val open: (SessionRef) -> Unit) {
    var asked by mutableStateOf(ReturnAsked())
        private set

    /** What was told of this undo is read. */
    private var read by mutableStateOf<String?>(null)

    val actions = ReturnActions(::ask, ::branch, ::go, ::close, ::settle, ::told)

    /** An undo that waits stays until it is settled; what it left is told until it is read. */
    fun pending(undo: PendingUndo?): PendingUndo? = undo?.takeIf { it.waits || it.operation != read }.also { shown = undo?.operation }

    private var shown: String? = null

    private fun ask(message: String) {
        asked = ReturnAsked(message)
        app.scope.launch {
            val question = failing({ GoingBack.Refused(Told(Say("Couldn’t undo"), it)) }) { app.cores.outlook(ref, message) }
            if (asked.message == message) asked = asked.copy(question = question)
        }
    }

    private fun close() {
        // What is under way comes to its end whether somebody looks or not.
        asked = if (asked.going) asked.copy(message = null) else ReturnAsked(branching = asked.branching)
    }

    private fun told() {
        read = shown
        asked = asked.copy(told = null, without = emptyList())
    }

    private fun go(way: WayBack) = work("Couldn’t undo") { app.cores.goBack(ref, way.back) }

    private fun settle(undo: PendingUndo, goOn: Boolean) =
        work(if (goOn) "Couldn’t undo" else "Couldn’t cancel the undo") { app.cores.settleUndo(ref, undo.operation, goOn) }

    private fun work(failed: String, call: suspend () -> WentBack) {
        if (asked.going) return
        asked = asked.copy(going = true)
        app.scope.launch {
            val went = failing({ WentBack(null, Told(Say(failed), it), null) }, call)
            val changed = went.changed
            asked =
                if (changed != null && asked.message != null) {
                    asked.copy(question = changed, going = false)
                } else {
                    ReturnAsked(told = went.left, without = went.prompt?.let { giveBack(ref, it) }.orEmpty())
                }
        }
    }

    private fun branch(row: String) {
        if (asked.branching != null) return
        asked = ReturnAsked(branching = row)
        app.scope.launch {
            val branch = failing({ Branch.Refused(Told(Say("Couldn’t continue in a new task"), it)) }) { app.cores.branchOff(ref, row) }
            asked =
                when (branch) {
                    is Branch.Refused -> {
                        ReturnAsked(told = branch.told)
                    }

                    is Branch.Opened -> {
                        branch.prompt?.let { giveBack(branch.session, it) }
                        open(branch.session)
                        ReturnAsked()
                    }
                }
        }
    }

    /** Puts the message into the field of [to]. Gives the names of the files that cannot be sent again from here. */
    private suspend fun giveBack(to: SessionRef, prompt: Returned): List<String> {
        val field: TextFieldState = app.drafts.message(to)
        if (prompt.text.isNotBlank()) field.giveBack(prompt.text)
        val (there, gone) = prompt.files.partition { it.bytes != null }
        val kept = withContext(Dispatchers.IO) { there.map { it.mime.startsWith("image/") to app.keepReturned(it.name, it.bytes!!) } }
        val slot = Slot.Talk(to)
        kept.filter { it.first }.map { it.second }.takeIf { it.isNotEmpty() }?.let { app.attaching.pictures(slot, it) }
        // They are on their way to the computer at once, as any other file of a conversation, and are copied for that.
        val files = kept.filter { !it.first }.map { it.second }
        val metered = app.porter.passing.value.net == Net.Metered
        if (files.isNotEmpty()) app.send(Destination(to.computer, to), files, emptyMap(), "", share = true, metered = metered)
        return gone.map { it.name }
    }

    /** A connection that is lost says why, in the words of the desktop. */
    private suspend fun <T> failing(instead: (Say) -> T, call: suspend () -> T): T = try {
        call()
    } catch (_: RefusedException) {
        instead(Say("connection lost"))
    }
}

/** A file that came back, where the field takes it from as from any other app. */
private fun Context.keepReturned(name: String, bytes: ByteArray): Uri = inTaken("${randomId()}/${name.substringAfterLast('/')}") { it.writeBytes(bytes) }
