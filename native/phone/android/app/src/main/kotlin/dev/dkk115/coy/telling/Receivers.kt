package dev.dkk115.coy.telling

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.core.FileAct
import dev.dkk115.coy.model.Decision
import dev.dkk115.coy.model.FileRef
import dev.dkk115.coy.model.RequestRef
import dev.dkk115.coy.store.Reply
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

/** The buttons of files in a notification. They hold for the files that were in it, and not for those that came since. */
class FilesReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext as CoyApp
        val computers = intent.getStringArrayExtra(COMPUTERS) ?: return
        val ids = intent.getStringArrayExtra(IDS) ?: return
        val files = computers.zip(ids) { computer, id -> FileRef(computer, id) }
        val what = intent.getStringExtra(WHAT) ?: return
        val pending = goAsync()
        app.scope.launch {
            withTimeoutOrNull(8.seconds) {
                app.computers.started()
                // The app may have been started for this, and is only sure to live until it has passed the word on.
                files.map { it.computer }.distinct().forEach { app.cores.filesOpen(it) }
            }
            when (what) {
                PAUSE -> {
                    app.fileTeller.paused(files)
                    app.porter.act(files, FileAct.Pause)
                }

                RESUME -> {
                    app.porter.act(files, FileAct.Resume)
                }

                else -> {
                    Reply.entries.find { it.name == what }?.let { app.porter.answer(files, it, intent.getBooleanExtra(METERED, false)) }
                }
            }
            // Whoever has just pressed a button of a notification may start the service.
            app.stayConnected()
            pending.finish()
        }
    }

    companion object {
        const val COMPUTERS = "computers"
        const val IDS = "ids"
        const val WHAT = "what"

        /** The question said that it is about mobile data. */
        const val METERED = "metered"
        const val PAUSE = "pause"
        const val RESUME = "resume"
    }
}

/** The phone has started, or the app was updated: whoever wants to stay connected is connected again, without opening the app. */
class StartReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext as CoyApp
        if (intent.action == Intent.ACTION_MY_PACKAGE_REPLACED) app.updates.replaced()?.let(app.notifications::renewed)
        if (!app.keepsConnected.value) return
        val pending = goAsync()
        app.scope.launch {
            withTimeoutOrNull(8.seconds) { app.computers.started() }
            app.stayConnected()
            pending.finish()
        }
    }
}
