package dev.dkk115.coy.ui.changes

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Became
import dev.dkk115.coy.model.Change
import dev.dkk115.coy.model.ChangedFile
import dev.dkk115.coy.model.UndoTold
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Fact
import dev.dkk115.coy.ui.parts.Facts
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Hairline
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.Pressable
import dev.dkk115.coy.ui.parts.TopBar
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.facts
import dev.dkk115.coy.ui.request.change
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.counted
import dev.dkk115.coy.words.text
import dev.dkk115.coy.ui.parts.Column as ReadingColumn

/** What is known of the change of a file that the person has opened. */
sealed interface Lines {
    data object Reading : Lines

    /** Null: there is nothing that could be shown. */
    data class Known(val change: Change?) : Lines

    data object Failed : Lines
}

/** The way back from what a turn changed. [possible] says for each direction whether there is something to be done. */
@Immutable
data class Undoing(
    val back: Boolean,
    val again: Boolean,
    /** The computer is there, and no turn is at work on the files. */
    val now: Boolean,
    val going: Boolean = false,
    val told: UndoTold? = null,
)

@Immutable
data class ChangesShown(
    /** What they belong to: the title of the conversation, or the branch. */
    val about: String?,
    /** Null while they are read. */
    val files: List<ChangedFile>?,
    /** What is said where there are none. */
    val none: String,
    val failed: Boolean = false,
    val leftOut: Int = 0,
    val open: Map<String, Lines> = emptyMap(),
    /** Null where nothing can be taken back. */
    val undoing: Undoing? = null,
)

@Immutable
data class ChangesActions(
    val back: () -> Unit = {},
    /** Opens a file, or shuts it. */
    val toggle: (String) -> Unit = {},
    /** Reads the change of a file once more. */
    val read: (String) -> Unit = {},
    /** Shows the whole file. */
    val open: (String) -> Unit = {},
    /** Reads which files there are once more. */
    val refresh: () -> Unit = {},
    val undo: (again: Boolean) -> Unit = {},
)

/** What has changed in files, one below the other: a touch on one opens its lines under it. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun ChangesScreen(shown: ChangesShown, actions: ChangesActions, modifier: Modifier = Modifier) {
    val colors = Coy.colors
    Column(
        modifier
            .fillMaxSize()
            .background(colors.sheet)
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)),
    ) {
        TopBar(
            text(R.string.changes),
            text(R.string.back),
            actions.back,
            under = shown.about?.let { { Text(it, color = colors.muted, style = Type.meta, maxLines = 1, overflow = TextOverflow.Ellipsis) } },
        )
        Hairline()
        val below = WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom).asPaddingValues().calculateBottomPadding()
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = below + 24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            val files = shown.files
            when {
                shown.failed -> item("failed") { Refused(actions.refresh) }
                files == null -> item("reading") { Reading() }
                files.isEmpty() -> item("none") { Note(shown.none) }
                else -> item("sum") { Sum(files, shown.undoing, actions.undo) }
            }
            for (file in files.orEmpty()) {
                val lines = shown.open[file.path]
                // A document or a picture has no lines, and is shown itself.
                val leads = file.binary && file.isThere
                // Whoever reads its lines sees whose they are.
                stickyHeader("file/${file.path}", contentType = "file") {
                    FileLine(file, lines != null, leads) { if (leads) actions.open(file.path) else actions.toggle(file.path) }
                }
                if (lines != null && file.isThere && lines !is Lines.Reading) {
                    item("open/${file.path}") {
                        Box(wide()) { Act(text(R.string.open_file), { actions.open(file.path) }, Modifier.padding(start = Edge - 16.dp), Look.Bare) }
                    }
                }
                if (lines != null) lines(file, lines) { actions.read(file.path) }
            }
            if (shown.leftOut > 0) item("left out") { Note(text(R.string.files_left_out, shown.leftOut)) }
        }
    }
}

private fun wide() = Modifier.widthIn(max = ReadingColumn).fillMaxWidth()

private fun LazyListScope.lines(file: ChangedFile, lines: Lines, onRead: () -> Unit) {
    val place = wide().padding(horizontal = Edge)
    when {
        lines is Lines.Reading -> {
            item("reading/${file.path}") { Reading() }
        }

        lines is Lines.Failed -> {
            item("failed/${file.path}") { Refused(onRead) }
        }

        lines is Lines.Known && lines.change != null -> {
            change(lines.change, place)
        }

        else -> {
            item("nothing/${file.path}") {
                Note(
                    text(
                        if (file.binary) {
                            R.string.change_binary
                        } else if (file.added + file.removed == 0) {
                            R.string.no_changes
                        } else {
                            R.string.change_too_large
                        },
                    ),
                )
            }
        }
    }
}

/** How much it is in all, and the way back. */
@Composable
private fun Sum(files: List<ChangedFile>, undoing: Undoing?, onUndo: (Boolean) -> Unit) {
    val colors = Coy.colors
    Column(wide().padding(horizontal = Edge).padding(top = 14.dp, bottom = 8.dp), Arrangement.spacedBy(10.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(counted(R.plurals.changed_files, files.size), Modifier.weight(1f, fill = false), style = Type.entry)
            LineCounts(files.sumOf { it.added }, files.sumOf { it.removed })
        }
        if (undoing == null) return@Column
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            if (undoing.back) Act(text(R.string.undo_changes), { onUndo(false) }, icon = Icons.Undo, enabled = undoing.now && !undoing.going)
            if (undoing.again) Act(text(R.string.reapply), { onUndo(true) }, icon = Icons.Again, enabled = undoing.now && !undoing.going)
            if (undoing.going) WorkingMark(size = 16.dp, color = colors.muted)
        }
        val told = undoing.told ?: return@Column
        val says = told.says ?: return@Column
        Column(Modifier.semantics { liveRegion = LiveRegionMode.Polite }, Arrangement.spacedBy(3.dp)) {
            Text(listOfNotNull(says, told.why).map { text(it) }.joinToString(": "), style = Type.body.breaking)
            for ((file, reason) in told.files) Facts(facts(file, reason?.let { text(it) }), color = colors.muted, style = Type.meta)
            told.note?.let { Text(text(it), color = colors.muted, style = Type.body.breaking) }
        }
    }
}

/** How many lines came and went. */
@Composable
fun LineCounts(added: Int, removed: Int, modifier: Modifier = Modifier) {
    Row(modifier, Arrangement.spacedBy(6.dp)) {
        if (added > 0) Text("+$added", color = Coy.colors.success, style = Type.meta, maxLines = 1)
        if (removed > 0) Text("\u2212$removed", color = Coy.colors.danger, style = Type.meta, maxLines = 1)
    }
}

@Composable
private fun FileLine(file: ChangedFile, open: Boolean, leads: Boolean, onClick: () -> Unit) {
    val colors = Coy.colors
    val state = if (leads) null else text(if (open) R.string.show_less else R.string.show_more)
    val became =
        when (file.became) {
            Became.Added -> R.string.file_added
            Became.Deleted -> R.string.file_deleted
            Became.Renamed -> R.string.file_renamed
            Became.Changed -> null
        }
    // What scrolls below it does not show through.
    Pressable(onClick, wide().background(colors.sheet).semantics { if (state != null) stateDescription = state }) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 52.dp).padding(horizontal = Edge, vertical = 8.dp),
            Arrangement.spacedBy(12.dp),
            Alignment.CenterVertically,
        ) {
            Glyph(Icons.File, size = 20.dp, tint = colors.muted)
            Column(Modifier.weight(1f)) {
                val whole = file.path.trimEnd('/')
                Text(whole.substringAfterLast('/'), style = Type.label, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
                val facts =
                    listOfNotNull(
                        became?.let { Fact(text(it), givesWay = false) },
                        Fact(text(R.string.undone), givesWay = false).takeIf { file.undone },
                        whole.substringBeforeLast('/', "").ifEmpty { null }?.let { Fact(it, givesWay = true) },
                    )
                if (facts.isNotEmpty()) Facts(facts, color = colors.muted, style = Type.meta, lines = 1)
            }
            LineCounts(file.added, file.removed)
            if (leads) {
                Glyph(Icons.Right, size = 16.dp, tint = colors.muted)
            } else {
                Glyph(Icons.Unfold, Modifier.rotate(if (open) 180f else 0f), size = 16.dp, tint = colors.muted)
            }
        }
    }
}

@Composable
private fun Note(words: String) = Text(words, wide().padding(horizontal = Edge, vertical = 12.dp), color = Coy.colors.muted, style = Type.body.breaking)

@Composable
private fun Refused(onAgain: () -> Unit) {
    Row(wide().padding(start = Edge, end = 4.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        Text(text(R.string.changes_unread), Modifier.weight(1f), color = Coy.colors.muted, style = Type.body.breaking)
        Act(text(R.string.try_again), onAgain, look = Look.Bare)
    }
}

@Composable
private fun Reading() {
    Row(wide().padding(horizontal = Edge, vertical = 12.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        WorkingMark(color = Coy.colors.muted)
        Text(text(R.string.loading), color = Coy.colors.muted, style = Type.body)
    }
}
