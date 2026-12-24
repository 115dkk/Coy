package dev.dkk115.coy.ui.files

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.core.FileAct
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.Parcel
import dev.dkk115.coy.model.Stage
import dev.dkk115.coy.model.Turn
import dev.dkk115.coy.store.Passing
import dev.dkk115.coy.ui.Place
import dev.dkk115.coy.ui.Places
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The files of [computer] as its page shows them. */
internal fun filesShown(passing: Passing, computer: Computer): FilesShown {
    val parcels = passing.files[computer.id]
    val all = parcels?.all.orEmpty()
    val asked = passing.questions.filter { it.computer == computer.id }
    val inQuestion = asked.flatMapTo(HashSet()) { question -> question.files.map { it.ref } }
    return FilesShown(
        computer.name,
        computer.there,
        asked,
        going = all.filter { it.isGoing && it.ref !in inQuestion }.asReversed(),
        past = all.filter { it.isOver && it.ref.id !in passing.hidden },
        awaitsWifi = all.filter { passing.turn(it) == Turn.AwaitsWifi }.mapTo(HashSet()) { it.ref },
        titles = computer.sessions.filter { it.title.isNotEmpty() }.associate { it.ref to it.title.lineSequence().first() },
        preparing = computer.id in passing.ready.values,
        known = parcels?.known == true || computer.there.not(),
    )
}

@Composable
internal fun FilesRoute(app: CoyApp, places: Places, id: String, back: Boolean) {
    val computers by app.cores.computers.collectAsStateWithLifecycle()
    val passing by app.porter.passing.collectAsStateWithLifecycle()
    val steady by app.porter.steady.collectAsStateWithLifecycle()
    val computer = computers.find { it.id == id }
    if (computer == null) {
        LaunchedEffect(id) { places.drop(Place.Files(id)) }
        return
    }
    val context = LocalContext.current
    val opener = remember(context) { Opener(context) }
    val scope = rememberCoroutineScope()
    var trouble by remember { mutableStateOf<FilesTrouble?>(null) }

    fun landed(file: Parcel, use: (String) -> Boolean) {
        val place = file.place?.takeIf { file.stage == Stage.Done } ?: return
        scope.launch {
            val there = withContext(Dispatchers.IO) { opener.isThere(place) }
            trouble =
                if (!there) {
                    FilesTrouble.Gone
                } else if (!use(place)) {
                    FilesTrouble.NoApp
                } else {
                    null
                }
        }
    }
    val shown = remember(passing, computer) { filesShown(passing, computer) }
    FilesScreen(
        shown.copy(steady = steady, trouble = trouble),
        FilesActions(
            back = places::back.takeIf { back },
            answer = { question, reply ->
                app.porter.answer(question.files.map { it.ref }, reply)
            },
            pause = { app.porter.act(listOf(it), FileAct.Pause) },
            resume = { app.porter.act(listOf(it), FileAct.Resume) },
            cancel = { app.porter.act(listOf(it), FileAct.Cancel) },
            goNow = app.porter::goNow,
            open = { file -> landed(file) { opener.open(it, file.name) } },
            share = { file -> landed(file) { opener.share(it, file.name) } },
            folder = { file -> landed(file, opener::folder) },
            talk = { places.go(Place.Talk(it)) },
            hide = { app.porter.hide(listOf(it)) },
            troubleRead = { trouble = null },
        ),
    )
}
