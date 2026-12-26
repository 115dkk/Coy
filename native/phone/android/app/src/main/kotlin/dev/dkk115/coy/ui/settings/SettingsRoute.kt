package dev.dkk115.coy.ui.settings

import android.Manifest
import android.app.NotificationManager
import android.content.Intent
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.dkk115.coy.BuildConfig
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.End
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.ui.Place
import dev.dkk115.coy.ui.Places
import dev.dkk115.coy.ui.parts.linkWords
import dev.dkk115.coy.ui.parts.rememberLeave
import dev.dkk115.coy.ui.parts.rememberNow
import dev.dkk115.coy.ui.parts.words
import dev.dkk115.coy.words.ago
import dev.dkk115.coy.words.moment
import dev.dkk115.coy.words.text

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
        ),
        asking = asking,
    )
}

@Composable
internal fun ComputerRoute(app: CoyApp, places: Places, id: String) {
    val computers by app.cores.computers.collectAsStateWithLifecycle()
    val paired by app.computers.all.collectAsStateWithLifecycle()
    val resources = LocalResources.current
    val now = rememberNow(everyMs = 10_000)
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
            remove = {
                places.back()
                app.remove(id)
            },
        ),
    )
}
