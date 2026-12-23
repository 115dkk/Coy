package dev.dkk115.coy.ui.task

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.core.Folder
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.folderName
import dev.dkk115.coy.ui.conversation.Field
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.IconAct
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.LinkLine
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.Pressable
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.largeText
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.LocalMotion
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text

/** The folders of a computer, as far as they are known. */
sealed interface Folders {
    data object Reading : Folders

    data object Failed : Folders

    data class Known(val all: List<Folder>) : Folders
}

/** What a new task starts with, besides its text. */
@Immutable
data class Start(val computer: Computer, val folder: String?)

@Immutable
data class NewTaskActions(
    val computer: (String) -> Unit = {},
    val folder: (String?) -> Unit = {},
    /** Somebody wants to choose a folder: the computer is asked for them. */
    val folders: () -> Unit = {},
    val start: () -> Unit = {},
    val close: () -> Unit = {},
)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NewTaskSheet(field: TextFieldState, start: Start, computers: List<Computer>, folders: Folders, actions: NewTaskActions) {
    ModalBottomSheet(
        onDismissRequest = actions.close,
        sheetState = rememberBottomSheetState(SheetValue.Hidden, enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded)),
        containerColor = if (Coy.colors.dark) Coy.colors.band else Coy.colors.base,
        scrimColor = Coy.colors.scrim,
        dragHandle = null,
    ) { NewTask(field, start, computers, folders, actions) }
}

private enum class Page { Text, Folder, Computer }

/** Text first: the folder and the computer are right for most tasks as they stand, and lie beside the button that starts it. */
@Composable
fun NewTask(
    field: TextFieldState,
    start: Start,
    computers: List<Computer>,
    folders: Folders,
    actions: NewTaskActions,
    modifier: Modifier = Modifier,
    first: Int = 0,
) {
    var page by rememberSaveable { mutableStateOf(Page.entries[first]) }
    val moves = LocalMotion.current
    AnimatedContent(
        page,
        modifier,
        transitionSpec = {
            if (moves) {
                fadeIn() togetherWith fadeOut()
            } else {
                fadeIn(androidx.compose.animation.core.snap()) togetherWith
                    fadeOut(androidx.compose.animation.core.snap())
            }
        },
        label = "page",
    ) { shown ->
        when (shown) {
            Page.Text -> {
                Writing(field, start, computers.size > 1, actions) { page = it }
            }

            Page.Folder -> {
                BackHandler { page = Page.Text }
                FolderList(start, folders, actions) { page = Page.Text }
            }

            Page.Computer -> {
                BackHandler { page = Page.Text }
                Choosing(text(R.string.computer_choice), { page = Page.Text }) {
                    items(computers.filter { it.link !is Link.Ended }, key = { it.id }) { computer ->
                        Choice(Icons.Computer, computer.name, null, computer.id == start.computer.id, under = { LinkLine(computer) }) {
                            actions.computer(computer.id)
                            page = Page.Text
                        }
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Writing(field: TextFieldState, start: Start, several: Boolean, actions: NewTaskActions, onPage: (Page) -> Unit) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    Column(Modifier.fillMaxWidth().padding(bottom = 12.dp)) {
        Row(Modifier.fillMaxWidth().padding(start = Edge, end = 6.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(text(R.string.new_task), Modifier.weight(1f).semantics { heading() }, style = Type.title)
            IconAct(Icons.Close, text(R.string.close), actions.close, tint = Coy.colors.muted)
        }
        Field(
            field,
            text(R.string.what_to_do),
            Modifier.fillMaxWidth().padding(horizontal = Edge, vertical = 8.dp).focusRequester(focus),
            lines = 4,
            onSend = { if (field.text.isNotBlank()) actions.start() },
        )
        if (!start.computer.there) LinkLine(start.computer, Modifier.padding(horizontal = Edge, vertical = 6.dp))
        val chips =
            @Composable { place: Modifier ->
                FlowRow(place, Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) {
                    Chip(Icons.Folder, start.folder?.let(::folderName) ?: text(R.string.no_project), text(R.string.folder_choice)) {
                        actions.folders()
                        onPage(Page.Folder)
                    }
                    if (several) Chip(Icons.Computer, start.computer.name, text(R.string.computer_choice)) { onPage(Page.Computer) }
                }
            }
        val begin =
            @Composable { place: Modifier -> Act(text(R.string.start), actions.start, place, Look.Filled, enabled = field.text.isNotBlank()) }
        val around = Modifier.fillMaxWidth().padding(start = 14.dp, end = 14.dp, top = 8.dp)
        if (largeText) {
            Column(around, Arrangement.spacedBy(10.dp)) {
                chips(Modifier)
                begin(Modifier.fillMaxWidth())
            }
        } else {
            Row(around, Arrangement.spacedBy(8.dp), Alignment.Bottom) {
                chips(Modifier.weight(1f))
                begin(Modifier)
            }
        }
    }
}

/** Something that is chosen already and can be chosen otherwise. */
@Composable
private fun Chip(icon: ImageVector, name: String, says: String, onClick: () -> Unit) {
    val colors = Coy.colors
    val shape = RoundedCornerShape(12.dp)
    // Heard alone, the name does not say what is chosen here.
    Pressable(onClick, Modifier.border(1.dp, colors.border, shape).semantics { contentDescription = "$says, $name" }, shape) {
        Row(Modifier.heightIn(min = TouchSize).padding(start = 12.dp, end = 8.dp), Arrangement.spacedBy(7.dp), Alignment.CenterVertically) {
            Glyph(icon, size = 18.dp, tint = colors.muted)
            Text(name, Modifier.widthIn(max = 200.dp).weight(1f, fill = false), style = Type.button, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Glyph(Icons.Unfold, size = 16.dp, tint = colors.muted)
        }
    }
}

@Composable
private fun Choosing(title: String, onBack: () -> Unit, entries: androidx.compose.foundation.lazy.LazyListScope.() -> Unit) {
    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth().padding(start = 6.dp, end = Edge, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            IconAct(Icons.Back, text(R.string.back), onBack)
            Text(title, Modifier.weight(1f).semantics { heading() }, style = Type.title)
        }
        LazyColumn(Modifier.fillMaxWidth().padding(horizontal = 8.dp).padding(bottom = 12.dp), content = entries)
    }
}

@Composable
private fun FolderList(start: Start, folders: Folders, actions: NewTaskActions, onDone: () -> Unit) {
    val choose = { folder: String? ->
        actions.folder(folder)
        onDone()
    }
    Choosing(text(R.string.folder_choice), onDone) {
        item { Choice(Icons.Thought, text(R.string.no_project), null, start.folder == null) { choose(null) } }
        when (folders) {
            Folders.Reading -> {
                item {
                    Row(Modifier.fillMaxWidth().padding(16.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                        WorkingMark(color = Coy.colors.muted)
                        Text(text(R.string.loading), color = Coy.colors.muted, style = Type.body)
                    }
                }
            }

            Folders.Failed -> {
                item {
                    Column(Modifier.fillMaxWidth().padding(12.dp), Arrangement.spacedBy(10.dp)) {
                        Text(text(R.string.folders_failed), color = Coy.colors.muted, style = Type.body)
                        Act(text(R.string.try_again), actions.folders)
                    }
                }
            }

            is Folders.Known -> {
                if (folders.all.isEmpty()) item { Text(text(R.string.folders_none), Modifier.padding(16.dp), color = Coy.colors.muted, style = Type.body) }
                items(folders.all, key = {
                    it.path
                }) { folder -> Choice(Icons.Folder, folder.name, folder.path, start.folder == folder.path) { choose(folder.path) } }
            }
        }
    }
}

@Composable
private fun Choice(icon: ImageVector, name: String, path: String?, chosen: Boolean, under: (@Composable () -> Unit)? = null, onClick: () -> Unit) {
    val colors = Coy.colors
    Pressable(
        onClick,
        Modifier.fillMaxWidth().semantics {
            role = Role.RadioButton
            selected = chosen
        },
        RoundedCornerShape(12.dp),
    ) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 12.dp, vertical = 8.dp),
            Arrangement.spacedBy(12.dp),
            Alignment.CenterVertically,
        ) {
            Glyph(icon, tint = colors.muted)
            Column(Modifier.weight(1f)) {
                Text(name, style = Type.entry, maxLines = 1, overflow = TextOverflow.Ellipsis)
                // The end of a path tells two folders of one name apart.
                if (path != null) Text(path, color = colors.muted, style = Type.code, maxLines = 1, overflow = TextOverflow.StartEllipsis)
                under?.invoke()
            }
            if (chosen) Glyph(Icons.Check, tint = colors.accent)
        }
    }
}
