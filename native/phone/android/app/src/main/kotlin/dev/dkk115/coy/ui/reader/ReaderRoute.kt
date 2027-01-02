package dev.dkk115.coy.ui.reader

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.ui.Links
import dev.dkk115.coy.ui.Place
import dev.dkk115.coy.ui.Places
import kotlinx.coroutines.delay

@Composable
internal fun ReaderRoute(app: CoyApp, places: Places, place: Place.File) {
    val computers by app.cores.computers.collectAsStateWithLifecycle()
    val computer = computers.find { it.id == place.ref.computer }
    if (computer == null) {
        LaunchedEffect(place) { places.drop(place) }
        return
    }
    val reader = remember(place) { app.readers.of(place) }
    val state = rememberReaderState(place.line)
    LaunchedEffect(reader) { reader.open(state.lines.firstVisibleItemIndex, state.blocks.firstVisibleItemIndex) }
    LaunchedEffect(reader) { reader.work() }
    LaunchedEffect(reader, computer.there) { if (computer.there) reader.returned() }
    DisposableEffect(reader) { onDispose(reader::rest) }
    val seen = reader.seen
    val waits = reader.trouble == null && (seen == null || (seen as? Seen.Locked)?.isOpening == true)
    var isSlow by remember(reader) { mutableStateOf(false) }
    LaunchedEffect(reader, waits) {
        isSlow = false
        if (waits) {
            delay(PATIENCE_MS)
            isSlow = true
        }
    }
    val file = reader.file
    val path = place.path.replace('\\', '/').trimEnd('/')
    val shown =
        ReaderShown(
            computer = computer.name,
            name = file?.name ?: path.substringAfterLast('/'),
            folder = file?.folder ?: path.substringBeforeLast('/', ""),
            kind = file?.kind,
            seen = seen,
            line = place.line,
            trouble = reader.trouble,
            stays = reader.stays,
            isSlow = isSlow,
            isRenewing = reader.isRenewing,
            copies = reader.copies,
        )
    val actions =
        remember(reader, places) {
            ReaderActions(
                back = places::back,
                again = reader::again,
                copy = reader::whole,
                more = reader::more,
                moreAgain = reader::onAgain,
                unlock = { reader.unlock(it) },
                larger = reader::larger,
                sees = { reader.sees(it) },
                enlarges = { reader.enlarges(it) },
                tryPage = { reader.tryPage(it) },
                measured = reader::measured,
            )
        }
    Links(app, places, place.ref, file?.folder) { ReaderScreen(shown, actions, state = state) }
}
