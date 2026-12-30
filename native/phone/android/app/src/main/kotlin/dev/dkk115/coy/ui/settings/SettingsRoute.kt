package dev.dkk115.coy.ui.settings

import android.Manifest
import android.app.NotificationManager
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.res.Resources
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.core.net.toUri
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.dkk115.coy.BuildConfig
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.R
import dev.dkk115.coy.core.RefusedException
import dev.dkk115.coy.dev.DevDoor
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.ComputerUpdate
import dev.dkk115.coy.model.End
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.Net
import dev.dkk115.coy.ui.Place
import dev.dkk115.coy.ui.Places
import dev.dkk115.coy.ui.parts.linkWords
import dev.dkk115.coy.ui.parts.rememberLeave
import dev.dkk115.coy.ui.parts.rememberNow
import dev.dkk115.coy.ui.parts.words
import dev.dkk115.coy.words.ago
import dev.dkk115.coy.words.moment
import dev.dkk115.coy.words.text
import kotlinx.coroutines.launch

/** The version, and what kind of build it is when it is not a released one. */
internal fun versionWords() = listOf(BuildConfig.VERSION_NAME, BuildConfig.BUILD_TYPE).filter { it != "release" }.joinToString(" ")

@Composable
internal fun SettingsRoute(app: CoyApp, places: Places) {
    val look by app.looks.state.collectAsStateWithLifecycle()
    val computers by app.cores.computers.collectAsStateWithLifecycle()
    val locked by app.lock.on.collectAsStateWithLifecycle()
    val resources = LocalResources.current
    val context = LocalContext.current
    val activity = LocalActivity.current
    val now = rememberNow(everyMs = 10_000)
    var lockable by remember { mutableStateOf(app.gate.there()) }
    val manager = remember { context.getSystemService(NotificationManager::class.java) }
    var noted by remember { mutableStateOf(manager.areNotificationsEnabled()) }
    val notes = rememberLeave(Manifest.permission.POST_NOTIFICATIONS) { noted = manager.areNotificationsEnabled() }
    val stays by app.keepsConnected.collectAsStateWithLifecycle()
    val asking by app.porter.asking.collectAsStateWithLifecycle()
    val updating = rememberUpdating(app)
    val updates = rememberUpdateActions(app)
    val asks = remember(app) { ComputerAsks(app) }
    // The person may have been to the phone's settings for it.
    LifecycleResumeEffect(Unit) {
        lockable = app.gate.there()
        noted = manager.areNotificationsEnabled()
        onPauseOrDispose {}
    }
    SettingsScreen(
        remember(computers, now, resources) {
            computers.map { computer ->
                val words = resources.linkWords(computer, now)
                ComputerLine(computer.id, computer.name, words?.what ?: resources.text(computer.from.words), words?.last)
            }
        },
        look,
        locked,
        lockable,
        versionWords(),
        noted,
        stays,
        SettingsActions(
            back = places::back,
            computer = { places.go(Place.AComputer(it)) },
            connect = { places.go(Place.Pairing) },
            look = app.looks::set,
            // Both ways: whoever has the phone in their hand for a moment must not take the lock away either.
            lock = { on ->
                val why = resources.text(if (on) R.string.lock_turn_on else R.string.lock_turn_off)
                if (activity != null) app.gate.ask(activity, why) { app.lock.set(on) }
            },
            phoneSettings = { context.startActivity(Intent(Settings.ACTION_SECURITY_SETTINGS)) },
            notes = {
                if (noted || Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU || notes.given || notes.refusedForGood) {
                    context.startActivity(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName))
                } else {
                    notes.ask()
                }
            },
            stay = app::keepConnected,
            receiving = { places.go(Place.Receiving) },
            about = { places.go(Place.About) },
            updates = updates,
            theirs = asks::ask,
        ),
        asking = asking,
        updating = updating,
        // Of a computer that is not there nothing can be asked, and its own page still says what it said last.
        theirs =
            computers.mapNotNull { computer ->
                asks.updating(computer, now, resources)?.takeIf { !it.away || it.restarting }?.let { NamedUpdating(computer.id, computer.name, it) }
            },
    )
}

/** What was asked of the computers about their versions, and which of it was refused. */
@Stable
private class ComputerAsks(private val app: CoyApp) {
    /** With what the computer had said until then: its next word is newer than the refusal. */
    private var refused by mutableStateOf(emptyMap<String, ComputerUpdate?>())

    fun ask(id: String, act: ComputerUpdate.Act) {
        refused -= id
        app.scope.launch {
            try {
                app.cores.updateComputer(id, act)
            } catch (_: RefusedException) {
                refused += id to app.cores.computers.value.find { it.id == id }?.update
            }
        }
    }

    fun updating(computer: Computer, now: Long, resources: Resources): ComputerUpdating? {
        val update = computer.update ?: return null
        val since = computer.untoldSince
        // It may also have been turned off while it waited, or not come back at all. Then it is away as any other.
        val restarting = since != null && update.restarts && update.waitsFor == null && now - since < RESTART_MS
        // The core goes on without the Coy that has the versions.
        if (since != null && !restarting && computer.there) return null
        val said = computer.id in refused && refused[computer.id] == update
        return ComputerUpdating(update, update.checkedAt?.let { resources.moment(it, now) }, since != null, restarting, said)
    }

    private companion object {
        /** A slow computer starts a new version in less. */
        const val RESTART_MS = 3 * 60_000L
    }
}

@Composable
internal fun AboutRoute(app: CoyApp, places: Places) {
    AboutScreen(
        versionWords(),
        { places.go(Place.License(it)) },
        places::back,
        knock = DevDoor.knock(),
        updating = rememberUpdating(app),
        updates = rememberUpdateActions(app),
    )
}

/** Null in an app that was built by hand: nobody publishes a next version of that. */
@Composable
private fun rememberUpdating(app: CoyApp): Updating? {
    if (!app.updates.possible) return null
    val state by app.updates.state.collectAsStateWithLifecycle()
    val asked by app.updates.asked.collectAsStateWithLifecycle()
    val looks by app.updates.looks.collectAsStateWithLifecycle()
    val passing by app.porter.passing.collectAsStateWithLifecycle()
    val resources = LocalResources.current
    val now = rememberNow(everyMs = 10_000)
    return Updating(state, asked?.let { resources.moment(it, now) }, looks, passing.net == Net.Metered)
}

@Composable
private fun rememberUpdateActions(app: CoyApp): UpdateActions {
    val context = LocalContext.current
    return remember(app, context) {
        // A phone may have no app for a page of the web, or no such page of its settings.
        fun away(intent: Intent) {
            try {
                context.startActivity(intent)
            } catch (_: ActivityNotFoundException) {
            }
        }
        UpdateActions(
            ask = app.updates::ask,
            take = app.updates::take,
            stop = app.updates::stop,
            leave = { away(app.updates.leave()) },
            looks = app.updates::looks,
            page = { away(Intent(Intent.ACTION_VIEW, "https://github.com/115dkk/Coy/releases/tag/v${it.version}".toUri())) },
        )
    }
}

@Composable
internal fun ComputerRoute(app: CoyApp, places: Places, id: String) {
    val computers by app.cores.computers.collectAsStateWithLifecycle()
    val paired by app.computers.all.collectAsStateWithLifecycle()
    val resources = LocalResources.current
    val now = rememberNow(everyMs = 10_000)
    val asks = remember(app) { ComputerAsks(app) }
    val computer = computers.find { it.id == id }
    if (computer == null) {
        LaunchedEffect(id) { places.drop(Place.AComputer(id)) }
        return
    }
    val name = remember(id) { TextFieldState(computer.name) }
    LaunchedEffect(computer.name) { name.setTextAndPlaceCursorAtEnd(computer.name) }
    val link = computer.link
    ComputerScreen(
        ComputerFacts(
            name = computer.name,
            words = remember(computer, now, resources) { resources.linkWords(computer.copy(lastThere = null), now) },
            version = (link as? Link.Online)?.version,
            lastThere = computer.lastThere?.let { resources.ago(it, now) },
            firstConnected = paired[id]?.let { resources.moment(it.pairedAt, now) },
            mustPair = link == Link.Ended(End.Removed) || link == Link.Ended(End.KeyGone),
            from = computer.from,
            updating = asks.updating(computer, now, resources),
        ),
        name,
        ComputerActions(
            back = places::back,
            rename = { app.computers.rename(id, it) },
            again = { app.cores.again(id) },
            connect = { places.go(Place.Pairing) },
            settings = {
                app.configs.opens(id, "")
                places.go(Place.Config(id, ""))
            },
            files = { places.go(Place.Files(id)) },
            update = { asks.ask(id, it) },
            remove = {
                places.back()
                app.remove(id)
            },
        ),
    )
}
