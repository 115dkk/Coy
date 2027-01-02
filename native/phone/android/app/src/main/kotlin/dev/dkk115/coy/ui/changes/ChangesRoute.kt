package dev.dkk115.coy.ui.changes

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.R
import dev.dkk115.coy.core.RefusedException
import dev.dkk115.coy.model.ChangedFile
import dev.dkk115.coy.model.ChangesOf
import dev.dkk115.coy.model.Content
import dev.dkk115.coy.model.Conversation
import dev.dkk115.coy.model.ProjectChanges
import dev.dkk115.coy.model.Reading
import dev.dkk115.coy.model.TurnChanges
import dev.dkk115.coy.model.UndoTold
import dev.dkk115.coy.ui.Place
import dev.dkk115.coy.ui.Places
import dev.dkk115.coy.words.text
import kotlinx.coroutines.launch

/** What the person looks at of [of], and what they have done with it. [onNothing]: a file that they opened has no lines. */
@Stable
private class ChangesLook(private val app: CoyApp, private val of: ChangesOf, private val onNothing: (String) -> Unit) {
    val open = mutableStateMapOf<String, Lines>()

    /** The project's; null before they are read, and where there is no repository ([read] is true then). */
    var project by mutableStateOf<ProjectChanges?>(null)
        private set
    var read by mutableStateOf(false)
        private set
    var failed by mutableStateOf(false)
        private set
    var going by mutableStateOf(false)
        private set
    var told by mutableStateOf<UndoTold?>(null)
        private set

    /** Reads the project's files, and the lines of those that are open: work may have gone on there. */
    suspend fun look() {
        try {
            project = app.cores.projectChanges(of.ref)
            read = true
            failed = false
        } catch (_: RefusedException) {
            // What was read before stays to be read.
            failed = !read
            return
        }
        val there = project?.files.orEmpty().map { it.path }
        for (path in open.keys.toList()) if (path in there) lines(path) else open.remove(path)
    }

    fun refresh() {
        failed = false
        app.scope.launch { look() }
    }

    fun toggle(path: String) {
        if (open.remove(path) == null) read(path)
    }

    fun read(path: String) {
        open[path] = Lines.Reading
        app.scope.launch {
            lines(path)
            if (open[path] == Lines.Known(null)) onNothing(path)
        }
    }

    private suspend fun lines(path: String) {
        val now =
            try {
                Lines.Known(app.cores.changeOf(of, path))
            } catch (_: RefusedException) {
                Lines.Failed
            }
        // They may have shut it meanwhile. Lines that were read before are better than none.
        if (path in open && !(now is Lines.Failed && open[path] is Lines.Known)) open[path] = now
    }

    fun undo(checkpoint: String, again: Boolean) {
        if (going) return
        going = true
        told = null
        app.scope.launch {
            // A connection that is lost says so at the top of every page, and the files say how they stand once it is back.
            told =
                try {
                    app.cores.undoChanges(of.ref, checkpoint, again)
                } catch (_: RefusedException) {
                    null
                }
            going = false
        }
    }
}

/** The changes of a turn as the conversation has them now: whether they are taken back is told there. */
private fun Conversation.changesOf(checkpoint: String): TurnChanges? =
    rows.firstNotNullOfOrNull { row -> (row.content as? Content.TurnEnd)?.changes?.takeIf { it.checkpoint == checkpoint } }

@Composable
internal fun ChangesRoute(app: CoyApp, places: Places, of: ChangesOf) {
    DisposableEffect(of.ref) {
        app.cores.follow(of.ref)
        onDispose { app.cores.leave(of.ref) }
    }
    val conversation by app.cores.conversation(of.ref).collectAsStateWithLifecycle()
    val computers by app.cores.computers.collectAsStateWithLifecycle()
    val files = remember(of) { mutableStateOf(emptyList<ChangedFile>()) }
    val look =
        remember(app, of) {
            // A document or a picture that the computer has not told as one. What is only too large says so, and has its button.
            ChangesLook(app, of) { path ->
                val file = files.value.find { it.path == path }
                if (file?.isThere == true && file.added + file.removed == 0 && places.stack.last() == Place.Changes(of)) places.go(Place.File(of.ref, path))
            }
        }
    val there = computers.find { it.id == of.ref.computer }?.there == true
    val working = conversation.about?.working == true
    if (of is ChangesOf.AProject) LaunchedEffect(look, there, working) { if (there) look.look() }
    val shown =
        when (of) {
            is ChangesOf.ATurn -> {
                val turn = conversation.changesOf(of.checkpoint)
                val opening = conversation.state == Reading.Opening
                ChangesShown(
                    about = conversation.about?.title?.ifEmpty { null },
                    files = if (turn == null && opening) null else turn?.files.orEmpty(),
                    none = text(R.string.turn_changes_gone),
                    open = look.open,
                    undoing =
                        turn?.takeIf { it.canUndo || it.canReapply || look.told != null }?.let {
                            Undoing(it.canUndo, it.canReapply, there && !working, look.going, look.told)
                        },
                )
            }

            is ChangesOf.AProject -> {
                ChangesShown(
                    about = look.project?.branch,
                    files = if (look.read) look.project?.files.orEmpty() else null,
                    none = text(if (look.project == null) R.string.no_repository else R.string.no_project_changes),
                    failed = look.failed,
                    leftOut = look.project?.leftOut ?: 0,
                    open = look.open,
                )
            }
        }
    SideEffect { files.value = shown.files.orEmpty() }
    val actions =
        remember(places, look, of) {
            ChangesActions(
                back = places::back,
                toggle = look::toggle,
                read = look::read,
                open = { places.go(Place.File(of.ref, it)) },
                refresh = look::refresh,
                undo = { again -> if (of is ChangesOf.ATurn) look.undo(of.checkpoint, again) },
            )
        }
    ChangesScreen(shown, actions)
}
