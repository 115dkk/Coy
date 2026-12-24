package dev.dkk115.coy.telling

import android.app.ForegroundServiceStartNotAllowedException
import android.app.Service
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.IBinder
import android.util.Log
import dev.dkk115.coy.CoyApp
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.launch
import kotlin.time.Duration.Companion.seconds

/** The phone takes a few notifications in a second from an app, and nobody reads more. */
private val TOLD_EVERY = 1.seconds

/** Writes the notification for all that the app is held for anew when that has changed, for as long as this runs. */
internal suspend fun CoyApp.tellWhatGoes() {
    combine(stay, porter.passing, porter.steady, veiled) { _, _, _, _ -> }.conflate().collect {
        notifications.stay(stayingNotification())
        delay(TOLD_EVERY)
    }
}

/**
 * Keeps the app awake for as long as there is something to stay connected for ([stayFor]), and ends by itself after that. The connections are
 * those of the app; this only has the phone let them live.
 *
 * Its type is `connectedDevice`: the person's own computers, over the network. That one has no limit in time and may be started when the phone
 * has started, both unlike `dataSync`. Files go on under it with the screen off: the phone lets a service in the foreground use the network
 * and hold the processor awake ([Awake]) while it sleeps itself. A job of the phone's kind for transfers could not take a file that an agent
 * sends, since it has to be planned while the app is in sight.
 *
 * What another app shares comes with the start of the service, which holds the right to read it until it ends. The phone gives it back to a
 * service that it had to end.
 */
class StayService : Service() {
    private val app get() = application as CoyApp
    private var watch: Job? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // The phone wants this within seconds of the start, also when there turns out to be nothing to do.
        try {
            startForeground(Notifications.STAYING, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        } catch (refused: ForegroundServiceStartNotAllowedException) {
            // The phone started it again by itself, and does not let it be what it was.
            Log.w("Coy", "cannot stay connected: $refused")
            stopSelf()
            return START_NOT_STICKY
        }
        if (watch == null) {
            watch =
                app.scope.launch {
                    launch {
                        app.stay.collectLatest { stay ->
                            if (stay == null) {
                                // The next task may begin right after the one that has ended, and what has ended is still to be told.
                                delay(LINGER)
                                stopSelf()
                            }
                        }
                    }
                    app.tellWhatGoes()
                }
        }
        return when {
            intent?.clipData != null -> START_REDELIVER_INTENT

            // The phone starts it again when it had to end the app, for the person who wants to stay connected.
            app.keepsConnected.value -> START_STICKY

            else -> START_NOT_STICKY
        }
    }

    /** One for everything that the app is held for: the files, while some are on their way. */
    private fun notification() = app.stayingNotification()

    override fun onDestroy() {
        watch?.cancel()
        super.onDestroy()
    }

    companion object {
        private val LINGER = 15.seconds

        /** [shared]: what another app has handed over, to be read for as long as the service runs. */
        fun start(context: Context, shared: ClipData? = null) {
            val intent = Intent(context, StayService::class.java)
            if (shared != null) {
                intent.clipData = shared
                intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            try {
                context.startForegroundService(intent)
            } catch (refused: ForegroundServiceStartNotAllowedException) {
                // The app has been away for too long. It connects again when it is opened.
                Log.w("Coy", "cannot stay connected: $refused")
            } catch (refused: SecurityException) {
                // The other app has named a file and not lent it. What becomes of that is told where the file is.
                Log.w("Coy", "not lent: $refused")
                if (shared != null) start(context)
            }
        }
    }
}
