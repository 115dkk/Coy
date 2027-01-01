package dev.dkk115.coy.ui.folders

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.ModalNavigationDrawer
import androidx.compose.material3.Text
import androidx.compose.material3.rememberDrawerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.FolderPlace
import dev.dkk115.coy.model.FolderPlace.Kind
import dev.dkk115.coy.model.FolderTrouble
import dev.dkk115.coy.model.FolderView
import dev.dkk115.coy.model.FolderWay
import dev.dkk115.coy.model.above
import dev.dkk115.coy.model.folderName
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Choice
import dev.dkk115.coy.ui.parts.Choices
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.GroupName
import dev.dkk115.coy.ui.parts.Hairline
import dev.dkk115.coy.ui.parts.IconAct
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.Naming
import dev.dkk115.coy.ui.parts.Notice
import dev.dkk115.coy.ui.parts.Pressable
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.largeText
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import dev.dkk115.coy.ui.parts.Column as ReadingColumn

/** A folder of a computer that is looked into. */
@Immutable
data class FoldersShown(
    /** The computer's name. */
    val computer: String,
    /** Tells this folder from the ones before it: each keeps how far it was read. [FolderWay.COMPUTER]: the drives are shown instead of a folder. */
    val at: String,
    /** Null until the computer has said what is in it. */
    val view: FolderView?,
    val trouble: FolderTrouble? = null,
    /** Null until they are known. */
    val places: List<FolderPlace>? = null,
    /** The folder is being chosen. */
    val choosing: Boolean = false,
    /** Why that did not go. */
    val unchosen: FolderTrouble? = null,
    /** A new folder is being named. */
    val naming: NewFolder? = null,
)

/** A folder that is to be made: whether the computer is at it, and why it did not go. */
@Immutable
data class NewFolder(val making: Boolean = false, val unmade: FolderTrouble? = null)

@Immutable
data class FoldersActions(
    /** Into the folder at this path. */
    val into: (String) -> Unit = {},
    val choose: () -> Unit = {},
    /** Asks for the name of a new folder, or no more. */
    val name: (Boolean) -> Unit = {},
    /** Makes the folder of this name. */
    val make: (String) -> Unit = {},
    val again: () -> Unit = {},
    /** Leaves without a choice. */
    val close: () -> Unit = {},
)

/** From where on the wait for a folder is shown. Most come sooner, and a mark that comes and goes would only flicker. */
private const val SHOWS_AFTER = 400L

/** The folders of a computer, to choose one. The drives and the person's own folders lie to the left of it, behind a button. */
@Composable
fun FoldersScreen(shown: FoldersShown, actions: FoldersActions, modifier: Modifier = Modifier, open: Boolean = false) {
    val drawer = rememberDrawerState(if (open) DrawerValue.Open else DrawerValue.Closed)
    val scope = rememberCoroutineScope()
    val shut: () -> Unit = { scope.launch { drawer.close() } }
    ModalNavigationDrawer(
        drawerContent = {
            PlacesPane(shown) { path ->
                shut()
                actions.into(path)
            }
        },
        modifier = modifier,
        drawerState = drawer,
        // From the edge a finger goes back: the pane comes with its button alone.
        gesturesEnabled = drawer.isOpen,
        scrimColor = Coy.colors.scrim,
    ) {
        Column(Modifier.fillMaxSize().background(Coy.colors.sheet).windowInsetsPadding(WindowInsets.safeDrawing)) {
            Bar(shown, { scope.launch { drawer.open() } }, actions.close)
            Hairline()
            Box(Modifier.weight(1f).fillMaxWidth(), Alignment.TopCenter) { Inside(shown, actions) }
            Hairline()
            Below(shown, actions)
        }
    }
    BackHandler(drawer.isOpen) { shut() }
    shown.naming?.let { new ->
        val wrong = new.unmade?.let { if (it == FolderTrouble.OldComputer) text(R.string.computer_must_update, shown.computer) else text(it.says()) }
        val title = text(R.string.folder_new)
        Naming(title, text(R.string.folder_name), text(R.string.folder_make), actions.make, { actions.name(false) }, wrong = wrong, busy = new.making)
    }
}

@Composable
private fun Bar(shown: FoldersShown, onPlaces: () -> Unit, onClose: () -> Unit) {
    val path = shown.view?.path ?: shown.at
    Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(4.dp), verticalAlignment = Alignment.CenterVertically) {
        IconAct(Icons.Places, text(R.string.folder_places), onPlaces)
        Column(Modifier.weight(1f).padding(horizontal = 4.dp)) {
            val atDrives = shown.at == FolderWay.COMPUTER
            val name =
                when {
                    atDrives -> text(R.string.folder_computer)
                    shown.view != null -> shown.view.name
                    path.isNotEmpty() -> folderName(path)
                    else -> text(R.string.folder_choice)
                }
            Text(name, Modifier.semantics { heading() }, style = Type.title, maxLines = if (largeText) 2 else 1, overflow = TextOverflow.Ellipsis)
            // At the root of a drive the name is the path.
            if (atDrives) {
                Text(shown.computer, color = Coy.colors.muted, style = Type.body, maxLines = 1, overflow = TextOverflow.Ellipsis)
            } else if (path.isNotEmpty() && path != name) {
                Text(path, color = Coy.colors.muted, style = Type.code, maxLines = 1, overflow = TextOverflow.StartEllipsis)
            }
        }
        IconAct(Icons.Close, text(R.string.close), onClose)
    }
}

@Composable
private fun Inside(shown: FoldersShown, actions: FoldersActions) {
    val wide = Modifier.widthIn(max = ReadingColumn).fillMaxWidth()
    val kept = rememberSaveableStateHolder()
    val view = shown.view
    when {
        shown.trouble != null -> {
            Column(wide.verticalScroll(rememberScrollState()).padding(12.dp)) { Trouble(shown.trouble, shown.computer, actions.again) }
        }

        shown.at == FolderWay.COMPUTER -> {
            val drives = shown.places?.filter { it.kind == Kind.Drive }
            if (drives == null) Waiting() else kept.SaveableStateProvider(shown.at) { Drives(drives, wide, actions.into) }
        }

        view == null -> {
            Waiting()
        }

        else -> {
            kept.SaveableStateProvider(shown.at) { Listed(view, wide, actions) }
        }
    }
}

/** What the computer has above its folders. */
@Composable
private fun Drives(drives: List<FolderPlace>, wide: Modifier, onInto: (String) -> Unit) =
    LazyColumn(wide, rememberLazyListState(), PaddingValues(horizontal = 8.dp, vertical = 6.dp)) {
        items(drives, key = { it.path }) { drive -> Entry(Icons.Drive, drive.says(), { onInto(drive.path) }) }
    }

@Composable
private fun Listed(view: FolderView, wide: Modifier, actions: FoldersActions) {
    val colors = Coy.colors
    LazyColumn(wide, rememberLazyListState(), PaddingValues(horizontal = 8.dp, vertical = 6.dp)) {
        item("new") { Entry(Icons.Plus, text(R.string.folder_new), { actions.name(true) }) }
        if (view.inside.isEmpty()) {
            item("none") { Text(text(R.string.folder_empty), Modifier.padding(12.dp), color = colors.muted, style = Type.body) }
        }
        items(view.inside, key = { it.path }) { folder ->
            Entry(Icons.Folder, folder.name, { actions.into(folder.path) }) {
                if (folder.isRepository) {
                    val says = text(R.string.folder_repository)
                    Glyph(Icons.Branch, Modifier.semantics { contentDescription = says }, size = 18.dp, tint = colors.muted)
                }
            }
        }
        if (view.hasMore) {
            item("more") {
                Text(text(R.string.folder_many, view.inside.size), Modifier.padding(12.dp), color = colors.muted, style = Type.body)
            }
        }
    }
}

@Composable
private fun Entry(icon: ImageVector, name: String, onClick: () -> Unit, more: @Composable () -> Unit = {}) {
    Pressable(onClick, Modifier.fillMaxWidth(), RoundedCornerShape(12.dp)) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 52.dp).padding(horizontal = 12.dp, vertical = 8.dp),
            Arrangement.spacedBy(12.dp),
            Alignment.CenterVertically,
        ) {
            Glyph(icon, tint = Coy.colors.muted)
            Text(name, Modifier.weight(1f), style = Type.entry, maxLines = 2, overflow = TextOverflow.Ellipsis)
            more()
        }
    }
}

@Composable
private fun Waiting() {
    var late by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        delay(SHOWS_AFTER)
        late = true
    }
    if (!late) return
    Row(Modifier.fillMaxWidth().padding(Edge), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        WorkingMark(color = Coy.colors.muted)
        Text(text(R.string.loading), color = Coy.colors.muted, style = Type.body)
    }
}

@Composable
private fun Trouble(why: FolderTrouble, computer: String, onAgain: () -> Unit) = when (why) {
    FolderTrouble.OldComputer -> Notice(text(R.string.computer_must_update, computer), text(R.string.folders_old))
    else -> Notice(text(why.says()), null, button = text(R.string.try_again), onClick = onAgain)
}

private fun FolderTrouble.says() = when (this) {
    FolderTrouble.Gone -> R.string.folder_gone
    FolderTrouble.Denied -> R.string.folder_denied
    FolderTrouble.Taken -> R.string.folder_taken
    FolderTrouble.BadName -> R.string.folder_bad_name
    FolderTrouble.Unwritable -> R.string.folder_unwritable
    FolderTrouble.Away -> R.string.not_connected
    FolderTrouble.OldComputer, FolderTrouble.Failed -> R.string.folder_failed
}

/** What is done with the folder, under the thumb. */
@Composable
private fun Below(shown: FoldersShown, actions: FoldersActions) {
    val view = shown.view
    Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
        Column(Modifier.widthIn(max = ReadingColumn).fillMaxWidth().padding(horizontal = 12.dp, vertical = 10.dp), Arrangement.spacedBy(10.dp)) {
            if (shown.unchosen != null) Text(text(shown.unchosen.says()), color = Coy.colors.danger, style = Type.body)
            Choices {
                val above = view?.above(shown.places)
                Act(text(R.string.folder_up), { above?.let(actions.into) }, icon = Icons.Up, enabled = above != null)
                Act(text(R.string.folder_choose), actions.choose, look = Look.Filled, enabled = view != null && !shown.choosing)
            }
        }
    }
}

/** Where one can begin. */
@Composable
private fun PlacesPane(shown: FoldersShown, onInto: (String) -> Unit) {
    val colors = Coy.colors
    Column(
        Modifier
            .fillMaxHeight()
            .width(if (largeText) 320.dp else 296.dp)
            .background(if (colors.dark) colors.band else colors.base)
            .windowInsetsPadding(WindowInsets.safeDrawing)
            .verticalScroll(rememberScrollState())
            .padding(bottom = 12.dp),
    ) {
        Text(
            shown.computer,
            Modifier.padding(start = Edge, end = Edge, top = 18.dp).semantics { heading() },
            style = Type.title,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
        val places = shown.places
        when {
            places != null -> {
                val (drives, folders) = places.partition { it.kind == Kind.Drive }
                Group(text(R.string.places_drives), drives, shown.view?.path, onInto)
                Group(text(R.string.places_folders), folders, shown.view?.path, onInto)
            }

            shown.trouble == null -> {
                Waiting()
            }

            else -> {
                Text(text(shown.trouble.says()), Modifier.padding(Edge), color = colors.muted, style = Type.body)
            }
        }
    }
}

@Composable
private fun ColumnScope.Group(name: String, places: List<FolderPlace>, at: String?, onInto: (String) -> Unit) {
    if (places.isEmpty()) return
    GroupName(name)
    Column(Modifier.padding(horizontal = 8.dp)) {
        for (place in places) Choice(place.kind.icon(), place.says(), null, place.path == at) { onInto(place.path) }
    }
}

private fun Kind.icon(): ImageVector = when (this) {
    Kind.Home -> Icons.Home
    Kind.Desktop -> Icons.Computer
    Kind.Documents -> Icons.File
    Kind.Downloads -> Icons.Download
    Kind.Drive -> Icons.Drive
}

/** A drive goes by its letter, and by its name before that when somebody gave it one. */
@Composable
private fun FolderPlace.says(): String = when (kind) {
    Kind.Home -> text(R.string.place_home)
    Kind.Desktop -> text(R.string.place_desktop)
    Kind.Documents -> text(R.string.place_documents)
    Kind.Downloads -> text(R.string.place_downloads)
    Kind.Drive -> folderName(path).let { if (name.isEmpty() || name == it) it else "$name ($it)" }
}
