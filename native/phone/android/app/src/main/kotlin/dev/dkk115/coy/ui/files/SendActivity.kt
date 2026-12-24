package dev.dkk115.coy.ui.files

import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.R
import dev.dkk115.coy.core.Handed
import dev.dkk115.coy.core.Sources
import dev.dkk115.coy.model.Net
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.store.Destination
import dev.dkk115.coy.store.computerFor
import dev.dkk115.coy.store.talkFor
import dev.dkk115.coy.ui.LockScreen
import dev.dkk115.coy.ui.hideFromRecents
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.CoyTheme
import dev.dkk115.coy.words.text
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** What an app that shares something hands over: files, or a text alone. */
internal data class Shared(val files: List<Uri>, val words: String) {
    companion object {
        /** [own]: the name of this app. An address of its own would let another app send what is private here. */
        fun of(intent: Intent, own: String): Shared? {
            if (intent.action != Intent.ACTION_SEND && intent.action != Intent.ACTION_SEND_MULTIPLE) return null
            // The phone itself notes the files there as well. That can be read when another app has put something of its own beside them, a
            // kind that nobody else knows, on which all the rest cannot.
            val at = intent.reading { if (action == Intent.ACTION_SEND) listOfNotNull(stream()) else streams() }.orEmpty().ifEmpty { intent.noted() }
            val files = at.filter { Sources.isFromElsewhere(it, own) }.distinct()
            // Beside files a text is mostly a title that the other app has thought of.
            val words = if (at.isEmpty()) intent.reading { getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString() }.orEmpty() else ""
            return Shared(files, words).takeIf { it.files.isNotEmpty() || it.words.isNotBlank() }
        }

        /** What an intent from anywhere has to say; null when it cannot be read. */
        private fun <T> Intent.reading(read: Intent.() -> T): T? = try {
            read()
        } catch (_: RuntimeException) {
            null
        }

        private fun Intent.noted(): List<Uri> = clipData?.run { List(itemCount) { getItemAt(it).uri }.filterNotNull() }.orEmpty()

        @Suppress("DEPRECATION")
        private fun Intent.stream(): Uri? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
        } else {
            getParcelableExtra(Intent.EXTRA_STREAM) as? Uri
        }

        @Suppress("DEPRECATION")
        private fun Intent.streams(): List<Uri> = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java)
        } else {
            getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM)
        }.orEmpty().filterIsInstance<Uri>()
    }
}

/** "Coy" in the phone's share sheet. It is over as soon as the person has pressed send, and they are back where they came from. */
class SendActivity : ComponentActivity() {
    private val app get() = application as CoyApp

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val shared = Shared.of(intent, packageName) ?: return finish()
        enableEdgeToEdge()
        setContent {
            val look by app.looks.state.collectAsStateWithLifecycle()
            val locks by app.lock.on.collectAsStateWithLifecycle()
            LaunchedEffect(locks) { hideFromRecents(locks) }
            CoyTheme(look) {
                val locked by app.lock.closed.collectAsStateWithLifecycle()
                // The names of the conversations are behind the lock like everything else.
                if (locked) Locked() else Sheet(shared)
            }
        }
    }

    override fun onStart() {
        super.onStart()
        app.came()
    }

    override fun onStop() {
        app.went()
        super.onStop()
    }

    @Composable
    private fun Locked() {
        val why = text(R.string.locked)
        val ask = { app.gate.ask(this, why, app.lock::opened) }
        LifecycleResumeEffect(Unit) {
            if (app.gate.there()) ask() else app.lock.opened()
            onPauseOrDispose {}
        }
        LockScreen(ask)
    }

    @OptIn(ExperimentalMaterial3Api::class)
    @Composable
    private fun Sheet(shared: Shared) {
        ModalBottomSheet(
            onDismissRequest = ::finish,
            sheetState = rememberBottomSheetState(SheetValue.Hidden, enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded)),
            containerColor = if (Coy.colors.dark) Coy.colors.band else Coy.colors.base,
            scrimColor = Coy.colors.scrim,
            dragHandle = null,
        ) { Sending(shared) }
    }

    @Composable
    private fun Sending(shared: Shared) {
        val computers by app.cores.computers.collectAsStateWithLifecycle()
        val opened by app.computers.opened.collectAsStateWithLifecycle()
        val passing by app.porter.passing.collectAsStateWithLifecycle()
        val talks = remember { app.lastTalks.all() }
        val now = remember { System.currentTimeMillis() }
        var chosen by rememberSaveable { mutableStateOf<String?>(null) }
        val computer = computers.find { it.id == chosen } ?: computerFor(computers, talks, now)
        if (computer == null) {
            if (opened) SendNowhere({ startActivity(Intent(this, MainActivity::class.java)).also { finish() } }, ::finish)
            return
        }
        // What the person has chosen; before that, what is likely.
        var picked by rememberSaveable { mutableStateOf<List<String>?>(null) }
        val talk = picked.let { if (it == null) talkFor(computer, talks, now) else it.firstOrNull()?.let { session -> SessionRef(computer.id, session) } }
        val words = remember { TextFieldState(shared.words) }
        // After a start the computers are found one by one. What stands here once one has said what there is, or once the person has begun to
        // write, stays: they are about to press send, and look somewhere else.
        val settled = (computer.there && computer.known) || words.text.toString() != shared.words
        LaunchedEffect(settled, computer.id) {
            if (!settled) return@LaunchedEffect
            if (chosen == null) chosen = computer.id
            if (picked == null) picked = listOfNotNull(talk?.session)
        }
        val names = remember { mutableStateMapOf<Uri, Handed>() }
        LaunchedEffect(shared) { shared.files.forEach { at -> names[at] = withContext(Dispatchers.IO) { app.sources.look(at) } } }
        SendSheet(
            words,
            Share(
                shared.files.size,
                shared.files.singleOrNull()?.let { names[it]?.name },
                // Known once each of them has said how large it is.
                if (names.size ==
                    shared.files.size
                ) {
                    names.values.map { it.size }.let { sizes -> if (sizes.any { it == null }) null else sizes.sumOf { it ?: 0 } }
                } else {
                    null
                },
                computers,
                computer,
                computer.sessions.find { it.ref == talk },
                metered = passing.net == Net.Metered,
            ),
            ShareActions(
                computer = {
                    if (it != computer.id) picked = null
                    chosen = it
                },
                talk = { picked = listOfNotNull(it?.session) },
                send = send@{
                    // The sheet takes a moment to go, and a second tap in it is no second share.
                    if (isFinishing) return@send
                    app.send(
                        Destination(computer.id, computer.sessions.find { it.ref == talk }?.ref),
                        shared.files,
                        names.toMap(),
                        words.text.toString(),
                        share = true,
                        metered = passing.net == Net.Metered,
                    )
                    finish()
                },
                close = ::finish,
            ),
        )
    }
}
