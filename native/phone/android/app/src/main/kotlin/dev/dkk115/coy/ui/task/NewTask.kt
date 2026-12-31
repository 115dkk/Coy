package dev.dkk115.coy.ui.task

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.core.Folder
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.StartContext
import dev.dkk115.coy.model.folderName
import dev.dkk115.coy.ui.conversation.Command
import dev.dkk115.coy.ui.conversation.Composer
import dev.dkk115.coy.ui.conversation.FieldFiles
import dev.dkk115.coy.ui.conversation.Keys
import dev.dkk115.coy.ui.conversation.Names
import dev.dkk115.coy.ui.conversation.rememberGiving
import dev.dkk115.coy.ui.hooks.HookAsk
import dev.dkk115.coy.ui.hooks.HookOver
import dev.dkk115.coy.ui.hooks.rememberHookOver
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Choice
import dev.dkk115.coy.ui.parts.Choosing
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.LinkLine
import dev.dkk115.coy.ui.parts.ModelActions
import dev.dkk115.coy.ui.parts.ModelChip
import dev.dkk115.coy.ui.parts.ModelField
import dev.dkk115.coy.ui.parts.ModelSheet
import dev.dkk115.coy.ui.parts.Sheet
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
    /** The hooks of the folder wait for a yes or a no. One that runs as a task begins does so only if the answer is there by then. */
    val hooks: HookAsk? = null,
)

@Immutable
data class TaskActions(
    val computer: (String) -> Unit = {},
    val folder: (String?) -> Unit = {},
    /** Somebody wants to choose a folder: the computer is asked for them. */
    val folders: () -> Unit = {},
    /** To where any folder of the computer can be chosen. */
    val browse: () -> Unit = {},
    val start: () -> Unit = {},
    val model: ModelActions = ModelActions(),
    /** To a page of the computer's settings. */
    val page: (String) -> Unit = {},
    /** To the hooks of the computer. */
    val hooks: () -> Unit = {},
    /** To where tasks are looked for, and what is archived. */
    val find: () -> Unit = {},
)

/** Whether this command can be given before there is a conversation. */
private fun TaskField.takes(command: Command): Boolean = when (command) {
    Command.Goal, Command.Side, Command.Compact, Command.Context, Command.New -> false
    Command.Archived -> true
    Command.Ultracode -> computer.there && model.ultracode != null
    else -> computer.there
}

internal enum class Choosable { Folder, Computer, Model, Start }

/**
 * Text first: the folder and the computer are right for most tasks as they stand, and come with the keyboard. [asked]: something else on the
 * screen waits for the person's decision, and what is asked here takes no more than a line.
 */
@Composable
fun NewTask(task: TaskField, modifier: Modifier = Modifier, asked: Boolean = false) {
    val actions = task.actions
    var choosing by rememberSaveable { mutableStateOf<Choosable?>(null) }
    val close = { choosing = null }
    val hooks = rememberHookOver(task.hooks)
    val typing = WindowInsets.ime.getBottom(LocalDensity.current) > 0
    val offered = remember(task) { Command.entries.filter(task::takes) }
    val give = { command: Command, _: String ->
        when (command) {
            Command.Model, Command.Effort -> choosing = Choosable.Model
            Command.Ultracode -> actions.model.ultracode(task.model.ultracode != true)
            Command.Archived -> actions.find()
            Command.Hooks -> actions.hooks()
            else -> command.page?.let(actions.page)
        }
        Unit
    }
    val giving = rememberGiving(task.words, offered, give, first = true)
    Column(modifier) {
        HookOver(hooks, line = typing || asked, Modifier.padding(bottom = 8.dp), named = true)
        if (task.unasked != null) UnaskedLine(task.unasked, Modifier.padding(bottom = 6.dp))
        giving.refused?.let { UnaskedLine(it, Modifier.padding(bottom = 6.dp)) }
        Composer(
            task.words,
            text(R.string.what_to_do),
            task.files,
            { if (task.files.pieces.isNotEmpty() || !giving.gives()) actions.start() },
            Modifier.weight(1f, fill = false),
            name = text(R.string.new_task),
            goes = text(R.string.start),
            keys = task.keys,
            covered = choosing != null || hooks.whole,
            names = task.names.takeIf { task.computer.there },
            commands = giving.commands,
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
                val focus = LocalFocusManager.current
                val browse = {
                    // The keyboard comes back with the field, and not in the moment in which this screen leaves.
                    task.keys.leave(focus)
                    close()
                    actions.browse()
                }
                FolderList(task.folders, task.folder, actions.folders, onBrowse = browse) {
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

@Composable
internal fun ComputerList(task: TaskField, onChoose: (String) -> Unit) {
    Choosing(text(R.string.computer_choice)) {
        items(task.computers, key = { it.id }) { computer ->
            Choice(Icons.Computer, computer.name, null, computer.id == task.computer.id, under = { LinkLine(computer) }) { onChoose(computer.id) }
        }
    }
}

/**
 * The projects of a computer, of which one is [chosen] or none. [onAgain]: they are asked for once more. [onBrowse]: to its other folders, where
 * one of them may be chosen as well.
 */
@Composable
internal fun FolderList(
    folders: Folders,
    chosen: String?,
    onAgain: () -> Unit,
    title: String = text(R.string.folder_choice),
    onBrowse: (() -> Unit)? = null,
    onChoose: (String?) -> Unit,
) {
    Choosing(title) {
        item { Choice(Icons.Thought, text(R.string.no_project), null, chosen == null) { onChoose(null) } }
        if (onBrowse != null) item { Choice(Icons.Drive, text(R.string.folder_other), null, false, onClick = onBrowse) }
        folders(folders, chosen, onAgain, onChoose)
    }
}

private fun LazyListScope.folders(folders: Folders, chosen: String?, onAgain: () -> Unit, onChoose: (String?) -> Unit) = when (folders) {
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
                Act(text(R.string.try_again), onAgain)
            }
        }
    }

    is Folders.Known -> {
        if (folders.all.isEmpty()) item { Text(text(R.string.folders_none), Modifier.padding(16.dp), color = Coy.colors.muted, style = Type.body) }
        items(folders.all, key = { it.path }) { folder ->
            Choice(Icons.Folder, folder.name, folder.path, chosen == folder.path) { onChoose(folder.path) }
        }
    }
}
