package dev.dkk115.coy.ui.folders

import androidx.activity.compose.BackHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.model.FolderException
import dev.dkk115.coy.model.FolderPlace
import dev.dkk115.coy.model.FolderTrouble
import dev.dkk115.coy.model.FolderView
import dev.dkk115.coy.model.FolderWay
import dev.dkk115.coy.ui.Place
import dev.dkk115.coy.ui.Places
import dev.dkk115.coy.ui.task.NextTask
import kotlinx.coroutines.launch

private val WaySaver = listSaver<FolderWay, String>({ it.steps }) { FolderWay(it) }

/** Where the person looks for the folder of the next task. It begins in the one that is chosen already. */
@Composable
internal fun FoldersRoute(app: CoyApp, places: Places, place: Place.Folders, next: NextTask) {
    val computers by app.cores.computers.collectAsStateWithLifecycle()
    val computer = computers.find { it.id == place.computer }
    if (computer == null) {
        LaunchedEffect(place) { places.drop(place) }
        return
    }
    val id = computer.id
    val scope = rememberCoroutineScope()
    var way by rememberSaveable(stateSaver = WaySaver) { mutableStateOf(FolderWay(listOfNotNull(next.folder.takeIf { next.computer == id }))) }
    // What was seen stands there at once when the person comes back to it, and is read anew behind that.
    val seen = remember(id) { mutableStateMapOf<String, FolderView>() }
    var trouble by remember(id, way) { mutableStateOf<FolderTrouble?>(null) }
    var starts by remember(id) { mutableStateOf<List<FolderPlace>?>(null) }
    // A folder says itself what is wrong. Above the drives there is nothing but these.
    var placeless by remember(id) { mutableStateOf<FolderTrouble?>(null) }
    var again by remember { mutableIntStateOf(0) }
    var choosing by remember { mutableStateOf(false) }
    var unchosen by remember(way) { mutableStateOf<FolderTrouble?>(null) }
    var naming by remember(way) { mutableStateOf<NewFolder?>(null) }
    LaunchedEffect(id, way, computer.there, again) {
        val at = way.at
        if (at == FolderWay.COMPUTER) return@LaunchedEffect
        trouble =
            try {
                seen[at] = app.cores.lookInto(id, at.takeIf { it != FolderWay.START })
                null
            } catch (failure: FolderException) {
                failure.why
            }
    }
    LaunchedEffect(id, computer.there, again) {
        placeless =
            try {
                starts = app.cores.folderPlaces(id)
                null
            } catch (failure: FolderException) {
                // What is known already stays.
                failure.why.takeIf { starts == null }
            }
    }
    BackHandler(way.hasBefore) { way = way.back() }
    DisposableEffect(places) {
        onDispose { if (places.stack.last() == Place.Home) next.keys.want() }
    }
    val view = seen[way.at]
    val above = way.at == FolderWay.COMPUTER
    FoldersScreen(
        FoldersShown(computer.name, way.at, view.takeIf { trouble == null }, if (above) placeless else trouble, starts, choosing, unchosen, naming),
        FoldersActions(
            // The folder that it began in has no path until the computer says it.
            into = { if (it != view?.path) way = way.into(it) },
            close = places::back,
            again = {
                trouble = null
                placeless = null
                again++
            },
            name = { naming = if (it) NewFolder() else null },
            make = make@{ name ->
                if (view == null || naming?.making == true) return@make
                naming = NewFolder(making = true)
                scope.launch {
                    naming =
                        try {
                            val made = app.cores.makeFolder(id, view.path, name)
                            seen[made.path] = made
                            way = way.into(made.path)
                            null
                        } catch (failure: FolderException) {
                            // Whoever has closed the question meanwhile is not asked again.
                            naming?.let { NewFolder(unmade = failure.why) }
                        }
                }
            },
            choose = choose@{
                if (view == null || choosing) return@choose
                choosing = true
                scope.launch {
                    try {
                        val folder = app.cores.chooseFolder(id, view.path)
                        next.starts(id, folder.path)
                        places.drop(place)
                    } catch (failure: FolderException) {
                        unchosen = failure.why
                    } finally {
                        choosing = false
                    }
                }
            },
        ),
    )
}
