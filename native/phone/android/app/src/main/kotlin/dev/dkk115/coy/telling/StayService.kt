package dev.dkk115.coy.telling

import android.app.ForegroundServiceStartNotAllowedException
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.IBinder
import android.util.Log
import dev.dkk115.coy.CoyApp
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import kotlin.time.Duration.Companion.seconds

/**
 * Keeps the app awake for as long as there is something to stay connected for ([stayFor]), and ends by itself after that. The connections are
 * those of the app; this only has the phone let them live.
 *
 * Its type is `connectedDevice`: the person's own computers, over the network. That one has no limit in time and may be started when the phone
 * has started, both unlike `dataSync`.
 */
class StayService : Service() {
    private val app get() = application as CoyApp
    private var watch: Job? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // The phone wants this within seconds of the start, also when there turns out to be nothing to do.
        startForeground(Notifications.STAYING, app.notifications.staying(app.stay.value), ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        if (watch == null) {
            watch =
                app.scope.launch {
                    app.stay.collectLatest { stay ->
                        if (stay == null) {
                            // The next task may begin right after the one that has ended, and what has ended is still to be told.
                            delay(LINGER)
                            stopSelf()
                        } else {
                            app.notifications.stay(stay)
                        }
                    }
                }
        }
        // The phone starts it again when it had to end the app, for the person who wants to stay connected.
        return if (app.keepsConnected.value) START_STICKY else START_NOT_STICKY
    }

    override fun onDestroy() {
        watch?.cancel()
        super.onDestroy()
    }

    companion object {
        private val LINGER = 15.seconds

        fun start(context: Context) {
            try {
                context.startForegroundService(Intent(context, StayService::class.java))
            } catch (refused: ForegroundServiceStartNotAllowedException) {
                // The app has been away for too long. It connects again when it is opened.
                Log.w("Coy", "cannot stay connected: $refused")
            }
        }
    }
}
