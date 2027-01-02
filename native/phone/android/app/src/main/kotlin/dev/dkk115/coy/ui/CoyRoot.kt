package dev.dkk115.coy.ui

import androidx.activity.compose.LocalActivity
import androidx.compose.animation.ContentTransform
import androidx.compose.animation.Crossfade
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation3.runtime.NavEntry
import androidx.navigation3.ui.NavDisplay
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.R
import dev.dkk115.coy.core.RefusedException
import dev.dkk115.coy.dev.DevDoor
import dev.dkk115.coy.store.Outgoing
import dev.dkk115.coy.telling.Looking
import dev.dkk115.coy.ui.changes.ChangesRoute
import dev.dkk115.coy.ui.files.FilesRoute
import dev.dkk115.coy.ui.folders.FoldersRoute
import dev.dkk115.coy.ui.hooks.HooksRoute
import dev.dkk115.coy.ui.page.PageRoute
import dev.dkk115.coy.ui.pairing.PairingRoute
import dev.dkk115.coy.ui.parts.CoyMark
import dev.dkk115.coy.ui.parts.LocalShots
import dev.dkk115.coy.ui.parts.ShotAt
import dev.dkk115.coy.ui.parts.UprightHairline
import dev.dkk115.coy.ui.reader.ReaderRoute
import dev.dkk115.coy.ui.settings.AboutRoute
import dev.dkk115.coy.ui.settings.ComputerRoute
import dev.dkk115.coy.ui.settings.ConfigRoute
import dev.dkk115.coy.ui.settings.LicenceRoute
import dev.dkk115.coy.ui.settings.ReceivingRoute
import dev.dkk115.coy.ui.settings.SettingsRoute
import dev.dkk115.coy.ui.side.SideRoute
import dev.dkk115.coy.ui.task.NextTask
import dev.dkk115.coy.ui.task.rememberNextTask
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.LocalMotion
import dev.dkk115.coy.words.text

/** From this width on the list and a conversation stand beside each other. */
private val WIDE = 840.dp
private val LIST = 392.dp

/** The whole app: the way through its screens, and what they show from the state that lives longer than they do. */
@Composable
fun CoyRoot(app: CoyApp, places: Places = rememberPlaces()) {
    KeptFiles(app, places)
    val locked by app.lock.closed.collectAsStateWithLifecycle()
    if (locked) {
        LockRoute(app)
        return
    }
    val computers by app.cores.computers.collectAsStateWithLifecycle()
    val read by app.computers.opened.collectAsStateWithLifecycle()
    val stage =
        when {
            places.stack.last() == Place.Pairing -> Stage.Pairing

            computers.isNotEmpty() -> Stage.App

            read -> Stage.Welcome

            // The file with the computers is still being read. That takes a moment in which nothing may be said.
            else -> Stage.Nothing
        }
    Crossfade(stage, Modifier.fillMaxSize().background(Coy.colors.sheet), if (LocalMotion.current) tween(180) else snap(), label = "stage") { now ->
        when (now) {
            Stage.Nothing -> {}

            Stage.Welcome -> {
                val trouble by app.computers.trouble.collectAsStateWithLifecycle()
                WelcomeScreen({ places.go(Place.Pairing) }, Modifier.then(DevDoor.knock()), trouble, app.computers::forgetTrouble)
            }

            Stage.Pairing -> {
                PairingRoute(app, onLeave = places::back, onDone = places::home)
            }

            Stage.App -> {
                CompositionLocalProvider(LocalShots provides app.shots) { Computing(app, places) }
            }
        }
    }
}

/** An opened file goes with its place, and not already when the app is locked or turned. */
@Composable
private fun KeptFiles(app: CoyApp, places: Places) {
    val activity = LocalActivity.current
    LaunchedEffect(places) { snapshotFlow { places.stack.toList() }.collect(app.readers::keep) }
    DisposableEffect(places) { onDispose { if (activity?.isFinishing == true) app.readers.keep(emptyList()) } }
}

/** Null when the computer has none, or is not there to be asked. */
internal suspend fun CoyApp.smallPicture(at: ShotAt.There): ByteArray? = try {
    cores.thumbnail(at.computer, at.reference)
} catch (_: RefusedException) {
    null
}

/** What fills the whole screen, also that of a tablet. */
private enum class Stage { Nothing, Welcome, Pairing, App }

/** The app of someone who has a computer. */
@Composable
private fun Computing(app: CoyApp, places: Places) {
    val outgoing by app.outbox.all.collectAsStateWithLifecycle()
    LaunchedEffect(outgoing) {
        outgoing.filter { it.task && it.state == Outgoing.State.Arrived }.forEach { task ->
            task.ref?.let { places.started(task.id, it) }
            app.outbox.done(task.id)
        }
    }
    val next = rememberNextTask()
    BoxWithConstraints(Modifier.fillMaxSize().background(Coy.colors.sheet)) {
        val wide = maxWidth >= WIDE
        val going by app.going.collectAsStateWithLifecycle()
        LaunchedEffect(going) {
            going?.let(places::goFromHome)
            app.going.value = null
        }
        // Nobody is told by a notification what they have before their eyes.
        val place = places.stack.last()
        LifecycleStartEffect(place, wide) {
            app.looking.value = Looking(place, list = wide || place == Place.Home)
            onStopOrDispose { app.looking.value = null }
        }
        if (wide) {
            Panes({ HomeRoute(app, places, wide = true, next) }) { Way(app, places, wide = true, next) }
        } else {
            Way(app, places, wide = false, next)
        }
    }
}

/** Asks by itself once when the app comes in front, and again whenever the person says so. */
@Composable
private fun LockRoute(app: CoyApp) {
    val activity = LocalActivity.current ?: return
    val why = text(R.string.locked)
    val ask = { app.gate.ask(activity, why, app.lock::opened) }
    LifecycleResumeEffect(Unit) {
        // Whoever has taken the phone's own lock away since has had to open it for that.
        if (app.gate.there()) ask() else app.lock.opened()
        onPauseOrDispose {}
    }
    LockScreen(ask)
}

/** The list of sessions, and beside it what is open. */
@Composable
internal fun Panes(list: @Composable () -> Unit, open: @Composable () -> Unit) {
    Row(Modifier.fillMaxSize().background(Coy.colors.sheet)) {
        Box(Modifier.width(LIST)) { list() }
        UprightHairline(Modifier.fillMaxHeight())
        Box(Modifier.weight(1f)) { open() }
    }
}

@Composable
private fun Way(app: CoyApp, places: Places, wide: Boolean, next: NextTask, modifier: Modifier = Modifier) {
    val moves = LocalMotion.current
    NavDisplay(
        backStack = places.stack,
        modifier = modifier,
        onBack = places::back,
        transitionSpec = { step(moves && !wide, forward = true) },
        popTransitionSpec = { step(moves && !wide, forward = false) },
        predictivePopTransitionSpec = { step(moves && !wide, forward = false) },
        entryProvider = { place ->
            NavEntry(place, contentKey = places.name(place)) {
                when (place) {
                    // The first fills the screen instead ([CoyRoot]).
                    Place.Pairing, Place.Home -> {
                        if (wide) Beside() else HomeRoute(app, places, wide = false, next)
                    }

                    is Place.Talk -> {
                        Links(app, places, place.ref) { TalkRoute(app, places, place.ref, back = !wide || places.stack.indexOf(place) > 1) }
                    }

                    is Place.Side -> {
                        Links(app, places, place.ref) { SideRoute(app, places, place.ref) }
                    }

                    is Place.Starting -> {
                        StartingRoute(app, places, place.id, next, back = !wide)
                    }

                    is Place.Asked -> {
                        AskedRoute(app, places, place.ref)
                    }

                    is Place.Changes -> {
                        ChangesRoute(app, places, place.of)
                    }

                    Place.Find -> {
                        FindRoute(app, places)
                    }

                    Place.Settings -> {
                        SettingsRoute(app, places)
                    }

                    is Place.AComputer -> {
                        ComputerRoute(app, places, place.id)
                    }

                    is Place.Config -> {
                        ConfigRoute(app, places, place)
                    }

                    is Place.Hooks -> {
                        HooksRoute(app, places, place)
                    }

                    is Place.Files -> {
                        FilesRoute(app, places, place.computer, back = !wide || places.stack.indexOf(place) > 1)
                    }

                    is Place.Folders -> {
                        FoldersRoute(app, places, place, next)
                    }

                    is Place.Page -> {
                        PageRoute(app, places, place)
                    }

                    is Place.File -> {
                        ReaderRoute(app, places, place)
                    }

                    Place.Receiving -> {
                        ReceivingRoute(app, places)
                    }

                    Place.About -> {
                        AboutRoute(app, places)
                    }

                    is Place.License -> {
                        LicenceRoute(place.which, places::back)
                    }
                }
            }
        },
    )
}

private val Out = CubicBezierEasing(0.2f, 0.8f, 0.2f, 1f)

/** A screen that is gone to comes a little from the side that it lies on, and goes back there. */
private fun step(moves: Boolean, forward: Boolean): ContentTransform {
    if (!moves) return EnterTransition.None togetherWith ExitTransition.None
    val side = if (forward) 1 else -1
    val enter = slideInHorizontally(tween(260, easing = Out)) { it / 7 * side } + fadeIn(tween(200))
    val exit = slideOutHorizontally(tween(220, easing = Out)) { -it / 9 * side } + fadeOut(tween(140))
    return enter togetherWith exit
}

/** Nothing is open beside the list. */
@Composable
internal fun Beside() {
    Box(Modifier.fillMaxSize().background(Coy.colors.sheet), Alignment.Center) { CoyMark(Modifier.size(52.dp), Coy.colors.borderStrong) }
}
