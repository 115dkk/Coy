package dev.dkk115.coy.telling

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.model.Decision
import dev.dkk115.coy.model.RequestRef
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.time.Duration.Companion.seconds

/** The buttons of a request in a notification. The app may have been ended since that came, and is started for this. */
class AnswerReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext as CoyApp
        val ref = RequestRef(intent.getStringExtra(COMPUTER) ?: return, intent.getStringExtra(REQUEST) ?: return)
        val decision = if (intent.getBooleanExtra(ALLOWS, false)) Decision.Allow else Decision.Deny()
        val pending = goAsync()
        app.scope.launch {
            var ended = false
            val end = {
                if (!ended) pending.finish()
                ended = true
            }
            withTimeoutOrNull(PATIENCE) { app.computers.started() }
            app.teller.decide(ref, decision) { end() }
            // The answer may wait for the connection longer than the phone waits for this. Whoever taps on a notification may start the service.
            app.stayConnected()
            launch {
                kotlinx.coroutines.delay(PATIENCE)
                end()
            }
        }
    }

    companion object {
        const val COMPUTER = "computer"
        const val REQUEST = "request"
        const val ALLOWS = "allows"
        private val PATIENCE = 8.seconds
    }
}

/** The phone has started, or the app was updated: whoever wants to stay connected is connected again, without opening the app. */
class StartReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext as CoyApp
        if (!app.keepsConnected.value) return
        val pending = goAsync()
        app.scope.launch {
            withTimeoutOrNull(8.seconds) { app.computers.started() }
            app.stayConnected()
            pending.finish()
        }
    }
}
