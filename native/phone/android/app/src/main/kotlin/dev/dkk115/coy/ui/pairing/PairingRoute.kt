package dev.dkk115.coy.ui.pairing

import android.Manifest
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.SystemClock
import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.core.LocalNetwork
import dev.dkk115.coy.core.Pairing
import dev.dkk115.coy.ui.parts.rememberLeave

/** How long a sentence about a code that is none of Coy's stays after the camera has turned away from it. */
private const val OTHER_SEEN_MS = 2_500L

/** The page for USB tethering. It has no name in Android's documentation: where it is missing, the page above it is opened. */
private fun openTethering(context: Context) {
    val pages = listOf("android.settings.TETHER_SETTINGS", Settings.ACTION_WIRELESS_SETTINGS, Settings.ACTION_SETTINGS)
    for (page in pages) {
        if (runCatching { context.startActivity(Intent(page).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }.isSuccess) return
    }
}

/** [onLeave]: the person goes back. [onDone]: there is a new computer. */
@Composable
internal fun PairingRoute(app: CoyApp, onLeave: () -> Unit, onDone: () -> Unit) {
    val state by app.pairer.state.collectAsStateWithLifecycle()
    val own by app.ownNetworks.all.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val camera = rememberLeave(Manifest.permission.CAMERA)
    val network = rememberLeave(LocalNetwork.PERMISSION) { app.network.look() }
    val notes = rememberLeave(Manifest.permission.POST_NOTIFICATIONS) { if (it) onDone() }
    var broken by remember { mutableStateOf(false) }
    var otherAt by remember { mutableLongStateOf(0L) }
    val leave = {
        val done = state is Pairing.Done
        app.pairer.leave()
        if (done) onDone() else onLeave()
    }
    BackHandler(onBack = leave)
    // Whoever has come here wants the camera, and later on the connection. What it is for stands on the page behind the phone's question.
    LaunchedEffect(Unit) { if (!camera.given && state is Pairing.Scanning) camera.ask() }
    LaunchedEffect(state == Pairing.NeedsNetwork) { if (state == Pairing.NeedsNetwork && !network.refusedForGood) network.ask() }
    PairingScreen(
        state,
        sight =
            when {
                broken -> Sight.Broken
                camera.given -> Sight.On
                camera.refusedForGood -> Sight.Refused
                else -> Sight.Asks
            },
        networkRefused = network.refusedForGood,
        offersNotes = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && !notes.given && !notes.refusedForGood,
        PairingActions(
            leave = leave,
            camera = camera.ask,
            cameraAgain = { broken = false },
            network = network.ask,
            again = app.pairer::again,
            notes = notes.ask,
            done = leave,
            tethering = { openTethering(context) },
        ),
        cable = own.any { it.cable },
    ) { place ->
        QrCamera(
            onRead = { text ->
                val now = SystemClock.elapsedRealtime()
                if (text != null) {
                    otherAt = now
                    app.pairer.read(text)
                } else if (now - otherAt > OTHER_SEEN_MS) {
                    app.pairer.lookedAway()
                }
            },
            onBroken = { broken = true },
            place,
        )
    }
}
