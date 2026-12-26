package dev.dkk115.coy.ui

import android.app.Notification
import android.graphics.BitmapFactory
import android.os.Looper
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import androidx.activity.ComponentActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.children
import com.github.takahirom.roborazzi.ExperimentalRoborazziApi
import com.github.takahirom.roborazzi.captureScreenRoboImage
import dev.dkk115.coy.core.BookTrouble
import dev.dkk115.coy.core.Closing
import dev.dkk115.coy.core.Folder
import dev.dkk115.coy.core.LinkProblem
import dev.dkk115.coy.core.Pairing
import dev.dkk115.coy.core.PairingEnd
import dev.dkk115.coy.core.StepsPace
import dev.dkk115.coy.model.Ask
import dev.dkk115.coy.model.Asking
import dev.dkk115.coy.model.Cell
import dev.dkk115.coy.model.FileRef
import dev.dkk115.coy.model.Home
import dev.dkk115.coy.model.NoWay
import dev.dkk115.coy.store.Passing
import dev.dkk115.coy.telling.FileNote
import dev.dkk115.coy.telling.Notifications
import dev.dkk115.coy.telling.Stay
import dev.dkk115.coy.ui.conversation.ConversationScreen
import dev.dkk115.coy.ui.conversation.FieldFiles
import dev.dkk115.coy.ui.conversation.ModelsDetail
import dev.dkk115.coy.ui.conversation.ModelsToGoOn
import dev.dkk115.coy.ui.conversation.Plus
import dev.dkk115.coy.ui.conversation.ProgressDetail
import dev.dkk115.coy.ui.conversation.StepSheet
import dev.dkk115.coy.ui.conversation.Talk
import dev.dkk115.coy.ui.conversation.TalkActions
import dev.dkk115.coy.ui.conversation.UsageActions
import dev.dkk115.coy.ui.conversation.UsageAsked
import dev.dkk115.coy.ui.conversation.UsageDetail
import dev.dkk115.coy.ui.files.FilesActions
import dev.dkk115.coy.ui.files.FilesScreen
import dev.dkk115.coy.ui.files.FilesTrouble
import dev.dkk115.coy.ui.files.SendNowhere
import dev.dkk115.coy.ui.files.SendSheet
import dev.dkk115.coy.ui.files.Share
import dev.dkk115.coy.ui.files.ShareActions
import dev.dkk115.coy.ui.home.HomeActions
import dev.dkk115.coy.ui.home.HomeScreen
import dev.dkk115.coy.ui.pairing.PairingActions
import dev.dkk115.coy.ui.pairing.PairingScreen
import dev.dkk115.coy.ui.pairing.Sight
import dev.dkk115.coy.ui.parts.LinkWords
import dev.dkk115.coy.ui.parts.LocalClock
import dev.dkk115.coy.ui.request.RequestActions
import dev.dkk115.coy.ui.request.RequestAwaited
import dev.dkk115.coy.ui.request.RequestScreen
import dev.dkk115.coy.ui.settings.AboutScreen
import dev.dkk115.coy.ui.settings.ComputerActions
import dev.dkk115.coy.ui.settings.ComputerFacts
import dev.dkk115.coy.ui.settings.ComputerScreen
import dev.dkk115.coy.ui.settings.Licence
import dev.dkk115.coy.ui.settings.LicenceScreen
import dev.dkk115.coy.ui.settings.ReceivingScreen
import dev.dkk115.coy.ui.settings.SettingsActions
import dev.dkk115.coy.ui.settings.SettingsScreen
import dev.dkk115.coy.ui.settings.read
import dev.dkk115.coy.ui.task.Folders
import dev.dkk115.coy.ui.task.NewTaskActions
import dev.dkk115.coy.ui.task.NewTaskSheet
import dev.dkk115.coy.ui.task.Start
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.CoyTheme
import dev.dkk115.coy.ui.theme.LocalMotion
import dev.dkk115.coy.ui.theme.Look
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.RuleChain
import org.junit.rules.TestRule
import org.junit.runner.RunWith
import org.junit.runners.model.Statement
import org.robolectric.ParameterizedRobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.io.File

/** A screen in the state that [Shown] tells; true on a tablet. */
typealias Screen = @Composable (Shown, Boolean) -> Unit

/** A phone in somebody's hand, as they have set it. */
data class Held(val size: String, val language: String, val dark: Boolean, val font: Float) {
    private val screen =
        when (size) {
            "small" -> "w360dp-h640dp-xhdpi"
            "large" -> "w412dp-h915dp-xhdpi"
            else -> "w1280dp-h800dp-land-hdpi"
        }
    val qualifiers =
        "${if (language == "ko") "ko-rKR" else "de-rDE"}-$screen".replace(
            Regex("^([^-]+-[^-]+)-(w\\d+dp-h\\d+dp)(-land)?-(.*)$"),
            "$1-$2$3-${if (dark) "night" else "notnight"}-$4",
        )

    override fun toString() = "$size-$language-${if (dark) "dark" else "light"}-${(font * 100).toInt()}"
}

/**
 * Every screen in every state, as a picture. Those that are the hardest to get right are drawn on each run, so that a state that breaks a
 * screen fails here. `-Ppictures=<folder>` draws them all and keeps them to be looked at.
 */
@RunWith(ParameterizedRobolectricTestRunner::class)
@Config(sdk = [37])
class Pictures(private val name: String, private val held: Held) {
    private val rule = createAndroidComposeRule<ComponentActivity>()

    /** The phone has to be set before the activity starts. */
    @get:Rule
    val chain: TestRule =
        RuleChain
            .outerRule { base, _ ->
                object : Statement() {
                    override fun evaluate() {
                        RuntimeEnvironment.setQualifiers(held.qualifiers)
                        RuntimeEnvironment.setFontScale(held.font)
                        base.evaluate()
                    }
                }
            }.around(rule)

    @OptIn(ExperimentalRoborazziApi::class)
    @Test
    fun picture() {
        val only = System.getProperty("coy.picture")
        if (!only.isNullOrEmpty()) assumeTrue(Regex(only).containsMatchIn("$name-$held"))
        val shown = Shown(held.language == "ko")
        val screen = SCREENS.getValue(name)
        rule.setContent {
            CompositionLocalProvider(LocalMotion provides false, LocalClock provides { Shown.NOW }) {
                CoyTheme { screen(shown, held.size == "tablet") }
            }
        }
        rule.waitForIdle()
        // A screen that stands still is now and then captured without what is on it, though it is all there. Drawing it anew helps.
        redraw(rule.activity.window.decorView)
        shadowOf(Looper.getMainLooper()).idle()
        val kept = System.getProperty("coy.pictures")
        val file = if (kept != null) File(kept, "$name-$held.png") else File.createTempFile("picture", ".png")
        try {
            captureScreenRoboImage(file.path)
            assertTrue("$name-$held has nothing on it", colours(file) > 1)
        } finally {
            if (kept == null) file.delete()
        }
    }

    private fun redraw(view: View) {
        view.invalidate()
        if (view is ViewGroup) view.children.forEach(::redraw)
    }

    private fun colours(file: File): Int {
        val map = BitmapFactory.decodeFile(file.path)
        val row = IntArray(map.width)
        return (0 until map.height step 4)
            .flatMapTo(HashSet()) { y ->
                map.getPixels(row, 0, map.width, 0, y, map.width, 1)
                row.asIterable()
            }.size
            .also { map.recycle() }
    }

    companion object {
        /** What is open beside the list on a tablet, and alone on a phone. */
        @Composable
        private fun Open(shown: Shown, wide: Boolean, chosen: Boolean = true, content: @Composable () -> Unit) {
            if (!wide) return content()
            val home = remember { shown.homeNow() }
            Panes({ HomeScreen(home, HomeActions(), chosen = shown.home.takeIf { chosen }) }, content)
        }

        private fun home(state: Shown.() -> Home): Screen = { shown, wide ->
            val home = remember { shown.state() }
            if (wide) Panes({ HomeScreen(home, HomeActions()) }) { Beside() } else HomeScreen(home, HomeActions())
        }

        private fun settings(locked: Boolean = false, lockable: Boolean = true, several: Boolean = false): Screen = { shown, _ ->
            val lines =
                remember {
                    shown.lines().let { if (several) it else it.take(1) }
                }
            SettingsScreen(lines, Look(), locked, lockable, "0.1.0", notes = lockable, stays = locked, SettingsActions())
        }

        private fun licence(which: Licence): Screen = { _, _ ->
            val resources = LocalResources.current
            LicenceScreen(which.title, remember { which.read(resources) }, {})
        }

        private fun computer(asks: Boolean = false, facts: Shown.() -> ComputerFacts): Screen = { shown, _ ->
            val state = remember { shown.facts() }
            ComputerScreen(state, remember { TextFieldState(state.name) }, ComputerActions(), asks = asks)
        }

        /** Home with something at its top that only its caller knows. */
        private fun noted(trouble: BookTrouble? = null, networkRefused: Boolean = false, state: Shown.() -> Home): Screen = { shown, wide ->
            val home = remember { shown.state() }
            val list = @Composable { HomeScreen(home, HomeActions(), trouble = trouble, networkRefused = networkRefused) }
            if (wide) Panes(list) { Beside() } else list()
        }

        private fun pairing(sight: Sight = Sight.On, refused: Boolean = false, notes: Boolean = false, state: Shown.() -> Pairing): Screen = { shown, _ ->
            PairingScreen(remember { shown.state() }, sight, refused, notes, PairingActions()) { SeenCode(it) }
        }

        private fun talk(typed: String = "", state: Shown.() -> Talk): Screen = { shown, wide ->
            val field = remember { TextFieldState(typed) }
            val talk = remember { shown.state() }
            Open(shown, wide) { ConversationScreen(talk, field, TalkActions(back = {}.takeIf { !wide })) }
        }

        /** The same while the person types. The keyboard is a plate of the usual height: the phone tells the app no more of it either. */
        private fun typing(typed: String = "", state: Shown.() -> Talk): Screen = { shown, wide ->
            val high = 262.dp
            val (view, density) = LocalView.current to LocalDensity.current
            LaunchedEffect(Unit) {
                // With its first frames the window tells that there is no keyboard.
                repeat(3) { withFrameNanos {} }
                val keys = Insets.of(0, 0, 0, with(density) { high.roundToPx() })
                val told = WindowInsetsCompat.Builder().setInsets(WindowInsetsCompat.Type.ime(), keys).setVisible(WindowInsetsCompat.Type.ime(), true).build()
                ViewCompat.dispatchApplyWindowInsets(view.rootView, told)
            }
            Box {
                talk(typed, state)(shown, wide)
                Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(high).background(Color(if (Coy.colors.dark) 0xFF303134 else 0xFFD5D8DD)))
            }
        }

        /** The sheet of the steps, over the conversation. */
        private fun steps(unfolded: Boolean = false, state: Shown.() -> Talk): Screen = { shown, wide ->
            val talk = remember { shown.state() }
            Open(shown, wide) { ConversationScreen(talk, remember { TextFieldState() }, TalkActions(back = {}.takeIf { !wide })) }
            Sheet { ProgressDetail(talk.conversation!!.about!!.progress!!, talk.computer!!.there, unfolded = unfolded) }
        }

        /** The sheet of what the conversation uses, over it. [tight]: the size that the person is being warned of. */
        private fun usage(sized: Boolean = false, tight: Long? = null, asked: UsageAsked = UsageAsked(), state: Shown.() -> Talk): Screen = { shown, wide ->
            val talk = remember { shown.state() }
            Open(shown, wide) { ConversationScreen(talk, remember { TextFieldState() }, TalkActions(back = {}.takeIf { !wide })) }
            Sheet { UsageDetail(talk.conversation?.about?.use, talk.conversation?.about?.plan, asked, UsageActions(), sized = sized, tight = tight) }
        }

        /** The sheet of one of the steps, by its place, over the conversation. */
        private fun step(cell: Int, row: Int, state: Shown.() -> Talk): Screen = { shown, wide ->
            val talk = remember { shown.state() }
            Open(shown, wide) { ConversationScreen(talk, remember { TextFieldState() }, TalkActions(back = {}.takeIf { !wide })) }
            StepSheet((talk.cells[cell] as Cell.Steps).rows[row]) {}
        }

        /** The models to go on in, over the conversation that a limit has stopped. */
        private fun models(state: Shown.() -> ModelsToGoOn): Screen = { shown, wide ->
            val talk = remember { shown.talkLimit() }
            Open(shown, wide) { ConversationScreen(talk, remember { TextFieldState() }, TalkActions(back = {}.takeIf { !wide })) }
            Sheet { ModelsDetail(shown.state(), { _, _ -> }, {}) }
        }

        private fun request(open: Boolean = true, state: Shown.() -> Ask): Screen = { shown, wide ->
            val fields = remember { List(3) { TextFieldState() } }
            val ask = remember { shown.state() }
            Open(shown, wide, chosen = false) { RequestScreen(ask, open, shown.computer, RequestActions(words = fields::get)) }
        }

        private fun filesAtHome(at: Shown.() -> Home, state: Shown.() -> Passing): Screen = { shown, wide ->
            val home = remember { shown.at() }
            val passing = remember { shown.state() }
            val list = @Composable { HomeScreen(home, HomeActions(), questions = passing.questions, files = passing.traffic) }
            if (wide) Panes(list) { Beside() } else list()
        }

        private fun files(chosen: String? = null, there: Boolean = true, trouble: FilesTrouble? = null, state: Shown.() -> Passing): Screen = { shown, wide ->
            val page = remember { shown.filesPage(shown.state(), there).copy(trouble = trouble) }
            Open(shown, wide, chosen = false) { FilesScreen(page, FilesActions(back = {}.takeIf { !wide }), chosen = chosen?.let { FileRef("pc", it) }) }
        }

        /** The sheet over the app that something is shared from. */
        private fun sending(typed: Shown.() -> String = { "" }, first: Int = 0, state: Shown.() -> Share): Screen = { shown, _ ->
            val share = remember { shown.state() }
            val words = remember { TextFieldState(shown.typed()) }
            Over { SendSheet(words, share, ShareActions(), first = first) }
        }

        @OptIn(ExperimentalMaterial3Api::class)
        @Composable
        private fun Over(content: @Composable () -> Unit) {
            Box(Modifier.fillMaxSize().background(Color(0xFF6E7F8D)))
            Sheet(content)
        }

        @OptIn(ExperimentalMaterial3Api::class)
        @Composable
        private fun Sheet(content: @Composable () -> Unit) {
            ModalBottomSheet(
                {},
                sheetState = rememberBottomSheetState(SheetValue.Hidden, enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded)),
                containerColor = if (Coy.colors.dark) Coy.colors.band else Coy.colors.base,
                scrimColor = Coy.colors.scrim,
                dragHandle = null,
            ) { content() }
        }

        private fun receiving(asking: Asking, folder: String? = null): Screen = { _, _ -> ReceivingScreen(asking, folder, {}, {}, {}, {}) }

        /** Notifications as the phone draws them when they are pulled open, on its own grey. */
        @Suppress("DEPRECATION")
        private fun notes(state: Shown.(Notifications) -> List<Notification>): Screen = { shown, _ ->
            val context = LocalContext.current
            val drawn = remember { shown.state(Notifications(context, { false }, { false }) { Shown.NOW }) }
            Column(
                Modifier.fillMaxSize().background(if (Coy.colors.dark) Color(0xFF1B1B1F) else Color(0xFFE4E2E6)).padding(12.dp),
                Arrangement.spacedBy(10.dp),
            ) {
                drawn.forEach { note ->
                    Box(Modifier.clip(RoundedCornerShape(24.dp)).background(if (Coy.colors.dark) Color(0xFF2B2B30) else Color(0xFFFBF8FD))) {
                        AndroidView(
                            { Notification.Builder.recoverBuilder(it, note).createBigContentView().apply(it, FrameLayout(it)) },
                            Modifier.fillMaxWidth(),
                        )
                    }
                }
            }
        }

        private fun task(typed: Shown.() -> String, folder: String?, state: Shown.() -> Home): Screen = { shown, wide ->
            val home = remember { shown.state() }
            home { home }(shown, wide)
            val field = remember { TextFieldState(shown.typed()) }
            NewTaskSheet(field, Start(home.computers[0], folder), home.computers, Folders.Known(listOf(Folder("/home/mina/work/coy", "coy"))), NewTaskActions())
        }

        val SCREENS: Map<String, Screen> =
            linkedMapOf(
                "home-busy" to home { busy() },
                "home-calm" to home { calm() },
                "home-steps" to home { progress() },
                "home-several" to home { several() },
                "home-away" to home { away() },
                "home-no-network" to home { away(1, LinkProblem.NoNetwork) },
                "home-decided" to home { decided() },
                "home-starting" to home { starting() },
                "home-empty" to home { empty() },
                "home-connecting" to home { connecting() },
                "home-loading" to home { loading() },
                "home-removed" to home { ended(Closing.Removed) },
                "home-old-app" to home { ended(Closing.Contract(1u, 2u, 3u, "2.0.0")) },
                "home-key-gone" to home { keyGone() },
                "home-key-gone-one" to home { keyGone(pc = false) },
                "home-hindered" to noted { hindered() },
                "home-hindered-for-good" to noted(networkRefused = true) { hindered() },
                "home-damaged" to noted(BookTrouble.Damaged) { calm() },
                "talk-done" to talk { talkDone() },
                "talk-working" to talk { talkWorking() },
                "steps" to talk { talkSteps() },
                "steps-typing" to typing("OK") { talkSteps() },
                "steps-long" to talk { talkStepsLong() },
                "steps-asked" to talk { talkSteps(asks = true) },
                "steps-asked-typing" to typing { talkSteps(asks = true) },
                "steps-stopped" to talk { talkSteps(StepsPace.STOPPED) },
                "steps-away" to talk { talkStepsAway() },
                "steps-finished" to talk { talkStepsDone() },
                "steps-sheet" to steps { talkSteps() },
                "steps-sheet-unfolded" to steps(unfolded = true) { talkSteps() },
                "steps-sheet-long" to steps { talkStepsLong() },
                "steps-sheet-finished" to steps { talkStepsDone() },
                "steps-sheet-stopped" to steps { talkSteps(StepsPace.STOPPED) },
                "limit" to talk { talkLimit() },
                "limit-late" to talk { talkLimit(late = true) },
                "limit-refused" to talk { talkLimit(refused = NoWay.NotPlanned) },
                "limit-over" to talk { talkLimitOver() },
                "limit-left" to talk { talkLimitLeft() },
                "limit-models" to models { ModelsToGoOn.Known(models) },
                "limit-models-none" to models { ModelsToGoOn.Known(emptyList()) },
                "limit-models-failed" to models { ModelsToGoOn.Failed },
                "error-again" to talk { talkBroken() },
                "waits" to talk { talkWaits() },
                "waits-late" to talk { talkWaits(late = true) },
                "waits-typing" to typing("OK") { talkWaits(late = true) },
                "waits-steps" to talk { talkWaits(steps = true) },
                "waits-steps-typing" to typing("OK") { talkWaits(steps = true) },
                "waits-kept" to talk { talkWaits().run { copy(ways = ways.copy(notCancelled = true)) } },
                "home-waits" to home { waits() },
                "note-limit" to notes { all -> stops().map(all::drawn) + all.drawn(stops()[0]).publicVersion },
                "talk-asked" to talk { talkAsked() },
                "talk-question" to talk { talkAsking() },
                "talk-away" to talk { talkAway() },
                "talk-failed" to talk { talkFailed() },
                "talk-calls" to talk { talkCalls() },
                "talk-code" to talk("고맙습니다! Danke.") { talkCode() },
                "talk-opening" to talk { talkOpening() },
                "request-command" to request { requestCommand() },
                "request-edit" to request { requestEdit() },
                "request-takeover" to request { requestTakeover() },
                "request-question" to request { requestQuestion() },
                "request-questions" to request { requestQuestions() },
                "request-computer" to request { requestAtTheComputer() },
                "request-decided" to request { requestDecided() },
                "request-awaited" to { shown, _ -> RequestAwaited(remember { shown.connecting().computers.first() }, {}) },
                "request-over" to request(open = false) { requestCommand() },
                "task-new" to task({ "" }, null) { several() },
                "task-typed" to task({ task }, "/home/mina/work/shop-api") { busy() },
                "step" to step(cell = 1, row = 1) { talkDone() },
                "step-search" to step(cell = 1, row = 0) { talkCalls() },
                "home-file-asked" to filesAtHome({ calm() }) { filesAsked() },
                "home-file-stopped" to filesAtHome({ busy() }) { filesStopped() },
                "home-file-offered" to filesAtHome({ calm() }) { filesOffered() },
                "home-file-moving" to filesAtHome({ busy() }) { filesMoving() },
                "home-file-unheard" to filesAtHome({ away() }) { filesUnheard() },
                "home-file-many" to filesAtHome({ several() }) { filesMany() },
                "files" to files { filesBusy() },
                "files-asked" to files { filesStopped() },
                "files-wifi" to files { filesAwaitWifi() },
                "files-preparing" to files { filesBusy().copy(ready = mapOf("r1" to "pc", "r2" to "pc")) },
                "files-away" to files(there = false) { filesUnheard() },
                "files-lost-coming" to files { filesLost(comes = true) },
                "files-lost-going" to files { filesLost(comes = false) },
                "files-none" to files { filesNone() },
                "files-gone" to files(trouble = FilesTrouble.Gone) { filesBusy() },
                "files-choices" to files(chosen = "d1") { filesBusy() },
                "files-choices-going" to files(chosen = "f1") { filesAwaitWifi() },
                "talk-pieces" to talk { talkPieces() },
                "talk-plus" to
                    { shown, wide ->
                        Open(shown, wide) {
                            Box(Modifier.fillMaxSize().background(Coy.colors.sheet).padding(24.dp), Alignment.BottomStart) {
                                Plus(FieldFiles(emptyList(), metered = true, there = true, {}, {}, {}), opens = true)
                            }
                        }
                    },
                "talk-piece-lost" to talk { talkPieceLost() },
                "talk-named" to talk { talkNamed() },
                "talk-low" to talk { talkLow() },
                "sent-moving" to talk { sentMoving() },
                "sent-asked" to talk { sentAsked() },
                "sent-held" to talk { sentHeld() },
                "sent-kept" to talk { sentKept() },
                "sent-elsewhere" to talk { sentElsewhere() },
                "sent-many" to talk { sentMany() },
                "sent-trouble" to talk { sentMoving().copy(trouble = FilesTrouble.NoApp) },
                "request-secret" to request { requestSecret() },
                "usage-plan" to usage { talkPlan() },
                "usage-low" to usage { talkLow() },
                "usage-key" to usage { talkKey() },
                "usage-local" to usage { talkLocal() },
                "usage-sizes" to usage(sized = true) { talkPlan() },
                "usage-tight" to usage(sized = true, tight = 200_000) { talkPlan() },
                "usage-asking" to
                    usage(
                        asked = UsageAsked(asking = true),
                    ) { talkPlan().run { copy(conversation = conversation!!.let { it.copy(about = it.about!!.copy(plan = null)) }) } },
                "usage-unread" to usage(asked = UsageAsked(unread = true)) { talkLow() },
                "send" to sending { share() },
                "send-typed" to sending({ shareWords }) { share(metered = true) },
                "send-many" to sending { share(count = 24, downloads = true, metered = true) },
                "send-text" to sending({ "https://developer.android.com/training/sharing/receive" }) { share(count = 0) },
                "send-away" to sending { share(away = true) },
                "send-where" to sending(first = 1) { share() },
                "send-nowhere" to { _, _ -> Over { SendNowhere({}, {}) } },
                "receiving" to receiving(Asking.OnMobile),
                "receiving-folder" to receiving(Asking.Never, "Coy"),
                "note-files" to
                    notes { all ->
                        listOf(
                            all.files(filesMoving(), mapOf(FileRef("pc", "f1") to 23_400_000), there = true)!!,
                            all.drawn(FileNote.Asks(filesAsked().questions[0], fonts, null)),
                            all.drawn(FileNote.Came("pc", filesBusy().files.getValue("pc").all.filter { it.ref.id == "d1" }, null)),
                        )
                    },
                "note-facts" to notes { all -> listOf(all.staying(Stay(listOf(name to true), working = 3, waiting = 2))) },
                "note-steps" to
                    notes { all ->
                        val works = progress().computers[0].sessions.first { it.far?.inHand != null }
                        val stay = Stay(listOf(name to true), working = 1, waiting = 0, task = Stay.Task(works.title, works.far!!))
                        val less = stay.copy(task = Stay.Task(works.title, works.far.copy(inHand = null)))
                        listOf(all.staying(stay), all.staying(less), all.staying(stay).publicVersion)
                    },
                "note-files-more" to
                    notes { all ->
                        listOf(
                            all.files(filesMany(), emptyMap(), there = true)!!,
                            all.drawn(FileNote.Lost("pc", filesBusy().files.getValue("pc").all.filter { it.ref.id == "d3" }, null)),
                            all.drawn(FileNote.Paused("pc", filesMoving().moving, null)),
                        )
                    },
                "settings" to settings(),
                "settings-many" to settings(locked = true, several = true),
                "settings-no-lock" to settings(lockable = false),
                "computer" to computer { ComputerFacts(name, null, "0.3.21", null, firstConnected) },
                "computer-away" to computer { ComputerFacts(name, LinkWords(gone, advice), null, "3분 전", firstConnected) },
                "computer-removed" to computer { ComputerFacts(name, LinkWords(gone, advice), null, "3분 전", firstConnected, mustPair = true) },
                "computer-removing" to computer(asks = true) { ComputerFacts(name, null, "0.3.21", null, firstConnected) },
                "about" to { _, _ -> AboutScreen("0.1.0", {}, {}) },
                "licence" to licence(Licence.Parts),
                "licence-crates" to licence(Licence.Crates),
                "licence-mozilla" to licence(Licence.Mozilla),
                "locked" to { _, _ -> LockScreen({}) },
                "welcome" to { _, _ -> WelcomeScreen({}) },
                "welcome-damaged" to { _, _ -> WelcomeScreen({}, trouble = BookTrouble.Damaged) },
                "welcome-newer" to { _, _ -> WelcomeScreen({}, trouble = BookTrouble.Newer) },
                "pair-scanning" to pairing { Pairing.Scanning() },
                "pair-other" to pairing { Pairing.Scanning(other = true) },
                "pair-camera" to pairing(Sight.Asks) { Pairing.Scanning() },
                "pair-camera-refused" to pairing(Sight.Refused) { Pairing.Scanning() },
                "pair-camera-broken" to pairing(Sight.Broken) { Pairing.Scanning() },
                "pair-network" to pairing { Pairing.NeedsNetwork },
                "pair-network-refused" to pairing(refused = true) { Pairing.NeedsNetwork },
                "pair-reaching" to pairing { Pairing.Reaching },
                "pair-comparing" to pairing { Pairing.Comparing("482913") },
                "pair-done" to pairing { Pairing.Done(paired) },
                "pair-done-notes" to pairing(notes = true) { Pairing.Done(paired) },
                *PairingEnd.entries.map { "pair-over-${it.name.lowercase()}" to pairing { Pairing.Over(it) } }.toTypedArray(),
            )

        /** Each on every phone and tablet, light and dark, in Korean and German, with text of the usual size and of twice that. */
        private val every =
            listOf("small", "large", "tablet").flatMap { size ->
                listOf("ko", "de").flatMap { language ->
                    listOf(true, false).flatMap { dark -> listOf(1f, 2f).map { font -> Held(size, language, dark, font) } }
                }
            }

        /** What goes wrong goes wrong here first: the least room for the longest words, and the most room. */
        private val corners = listOf(Held("small", "de", dark = true, font = 2f), Held("tablet", "ko", dark = false, font = 1f))

        @JvmStatic
        @ParameterizedRobolectricTestRunner.Parameters(name = "{0}-{1}")
        fun all(): List<Array<Any>> {
            val phones = if (System.getProperty("coy.pictures") == null) corners else every
            return SCREENS.keys.flatMap { screen -> phones.map { arrayOf<Any>(screen, it) } }
        }
    }
}
