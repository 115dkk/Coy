package dev.dkk115.coy.ui.task

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.core.Folder
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.StartContext
import dev.dkk115.coy.model.folderName
import dev.dkk115.coy.ui.conversation.Composer
import dev.dkk115.coy.ui.conversation.FieldFiles
import dev.dkk115.coy.ui.conversation.Keys
import dev.dkk115.coy.ui.conversation.Names
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Choice
import dev.dkk115.coy.ui.parts.Choosing
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.LinkLine
import dev.dkk115.coy.ui.parts.ModelActions
import dev.dkk115.coy.ui.parts.ModelChip
import dev.dkk115.coy.ui.parts.ModelField
import dev.dkk115.coy.ui.parts.ModelSheet
import dev.dkk115.coy.ui.parts.SmallChip
import dev.dkk115.coy.ui.parts.UltracodeChip
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.largeText
import dev.dkk115.coy.ui.side.Unasked
import dev.dkk115.coy.ui.side.UnaskedLine
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text

/** The folders of a computer, as far as they are known. */
sealed interface Folders {
    data object Reading : Folders

    data object Failed : Folders

    data class Known(val all: List<Folder>) : Folders
}

/** What the person has chosen for the next task. It stays while they look at something else, as their words do. */
@Stable
class NextTask(computer: String? = null, folder: String? = null, ultracode: Boolean? = null) {
    /** Null: the one that is there. */
    var computer by mutableStateOf(computer)
        private set
    var folder by mutableStateOf(folder)
        private set

    /** Null leaves it to the computer. It holds for one task, however often its folder is changed. */
    var ultracode by mutableStateOf(ultracode)

    val keys = Keys()

    fun starts(computer: String? = null, folder: String? = null) {
        this.computer = computer
        this.folder = folder
    }

    /** The one before has gone: this one begins with nothing chosen. */
    fun anew() {
        starts()
        ultracode = null
    }

    companion object {
        val Saver =
            listSaver<NextTask, Any?>({ listOf(it.computer, it.folder, it.ultracode) }) { NextTask(it[0] as String?, it[1] as String?, it[2] as Boolean?) }
    }
}

@Composable
fun rememberNextTask(): NextTask = rememberSaveable(saver = NextTask.Saver) { NextTask() }

/** The field for a new task on the first screen, with what the task starts with. */
@Immutable
data class TaskField(
    val words: TextFieldState,
    val computer: Computer,
    val folder: String?,
    /** Those among which the person can choose. */
    val computers: List<Computer>,
    val folders: Folders,
    val files: FieldFiles,
    val actions: TaskActions = TaskActions(),
    val keys: Keys = Keys(),
    /** What it would begin with, once the computer has said so. */
    val start: StartContext? = null,
    /** The model that it begins on. */
    val model: ModelField = ModelField(),
    /** What its first message can name. */
    val names: Names = Names(),
    /** Why what is written did not go where it was meant to. */
    val unasked: Unasked? = null,
)

@Immutable
data class TaskActions(
    val computer: (String) -> Unit = {},
    val folder: (String?) -> Unit = {},
    /** Somebody wants to choose a folder: the computer is asked for them. */
    val folders: () -> Unit = {},
    val start: () -> Unit = {},
    val model: ModelActions = ModelActions(),
    /** To a page of the computer's settings. */
    val page: (String) -> Unit = {},
)

internal enum class Choosable { Folder, Computer, Model, Start }

/** Text first: the folder and the computer are right for most tasks as they stand, and come with the keyboard. */
@Composable
fun NewTask(task: TaskField, modifier: Modifier = Modifier) {
    val actions = task.actions
    var choosing by rememberSaveable { mutableStateOf<Choosable?>(null) }
    val close = { choosing = null }
    Column(modifier) {
        if (task.unasked != null) UnaskedLine(task.unasked, Modifier.padding(bottom = 6.dp))
        Composer(
            task.words,
            text(R.string.what_to_do),
            task.files,
            actions.start,
            Modifier.weight(1f, fill = false),
            name = text(R.string.new_task),
            goes = text(R.string.start),
            keys = task.keys,
            covered = choosing != null,
            names = task.names.takeIf { task.computer.there },
        ) { oneLine ->
            Chips(task, oneLine) {
                if (it == Choosable.Folder) actions.folders()
                choosing = it
            }
        }
    }
    when (choosing) {
        Choosable.Folder -> {
            Sheet(close) {
                FolderList(task) {
                    actions.folder(it)
                    close()
                }
            }
        }

        Choosable.Computer -> {
            Sheet(close) {
                ComputerList(task) {
                    actions.computer(it)
                    close()
                }
            }
        }

        Choosable.Model -> {
            ModelSheet(task.model, actions.model, close)
        }

        Choosable.Start -> {
            task.start?.let { start ->
                Sheet(close) {
                    StartDetail(start, {
                        close()
                        actions.page(it)
                    })
                }
            }
        }

        null -> {}
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Chips(task: TaskField, oneLine: Boolean, onChoose: (Choosable) -> Unit) {
    val folder = @Composable { place: Modifier ->
        SmallChip(Icons.Folder, task.folder?.let(::folderName) ?: text(R.string.no_project), text(R.string.folder_choice), place) {
            onChoose(Choosable.Folder)
        }
    }
    val computer = @Composable { place: Modifier ->
        if (task.computers.size > 1) SmallChip(Icons.Computer, task.computer.name, text(R.string.computer_choice), place) { onChoose(Choosable.Computer) }
    }
    val model = @Composable { place: Modifier -> ModelChip(task.model, place) { onChoose(Choosable.Model) } }
    val ultracode = @Composable { short: Boolean -> UltracodeChip(task.model, short) { onChoose(Choosable.Model) } }
    val start = @Composable { if (task.start != null) StartChip(task.start) { onChoose(Choosable.Start) } }
    val around = Modifier.fillMaxWidth().padding(start = 10.dp, end = 10.dp, bottom = 4.dp)
    if (oneLine) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            model(Modifier.widthIn(max = 280.dp))
            ultracode(false)
            folder(Modifier.widthIn(max = 280.dp))
            computer(Modifier.widthIn(max = 280.dp))
            start()
        }
    } else if (largeText) {
        // As high as a finger wants them, they need the room between them that smaller ones bring along.
        FlowRow(around.padding(bottom = 6.dp), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) {
            model(Modifier)
            ultracode(false)
            folder(Modifier)
            computer(Modifier)
            start()
        }
    } else {
        Column(around) {
            // What it begins with goes by the model.
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                model(Modifier.weight(1f, fill = false))
                ultracode(true)
                start()
            }
            // The folder has what the computer leaves of the line.
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                folder(Modifier.weight(1f, fill = false))
                computer(Modifier.widthIn(max = 150.dp))
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Sheet(onClose: () -> Unit, content: @Composable () -> Unit) {
    ModalBottomSheet(
        onDismissRequest = onClose,
        sheetState = rememberBottomSheetState(SheetValue.Hidden, enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded)),
        containerColor = if (Coy.colors.dark) Coy.colors.band else Coy.colors.base,
        scrimColor = Coy.colors.scrim,
        dragHandle = null,
    ) { content() }
}

@Composable
internal fun ComputerList(task: TaskField, onChoose: (String) -> Unit) {
    Choosing(text(R.string.computer_choice)) {
        items(task.computers, key = { it.id }) { computer ->
            Choice(Icons.Computer, computer.name, null, computer.id == task.computer.id, under = { LinkLine(computer) }) { onChoose(computer.id) }
        }
    }
}

@Composable
internal fun FolderList(task: TaskField, onChoose: (String?) -> Unit) {
    Choosing(text(R.string.folder_choice)) {
        item { Choice(Icons.Thought, text(R.string.no_project), null, task.folder == null) { onChoose(null) } }
        folders(task, onChoose)
    }
}

private fun LazyListScope.folders(task: TaskField, onChoose: (String?) -> Unit) = when (val folders = task.folders) {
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
                Act(text(R.string.try_again), task.actions.folders)
            }
        }
    }

    is Folders.Known -> {
        if (folders.all.isEmpty()) item { Text(text(R.string.folders_none), Modifier.padding(16.dp), color = Coy.colors.muted, style = Type.body) }
        items(folders.all, key = { it.path }) { folder ->
            Choice(Icons.Folder, folder.name, folder.path, task.folder == folder.path) { onChoose(folder.path) }
        }
    }
}
