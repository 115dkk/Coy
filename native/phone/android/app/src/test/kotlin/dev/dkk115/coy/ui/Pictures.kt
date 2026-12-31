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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.children
import com.github.takahirom.roborazzi.ExperimentalRoborazziApi
import com.github.takahirom.roborazzi.captureScreenRoboImage
import dev.dkk115.coy.core.BookTrouble
import dev.dkk115.coy.core.Closing
import dev.dkk115.coy.core.LinkProblem
import dev.dkk115.coy.core.Pairing
import dev.dkk115.coy.core.PairingEnd
import dev.dkk115.coy.core.StepsPace
import dev.dkk115.coy.model.Ask
import dev.dkk115.coy.model.Asking
import dev.dkk115.coy.model.Cache
import dev.dkk115.coy.model.Cell
import dev.dkk115.coy.model.ComputerUpdate
import dev.dkk115.coy.model.ComputerUpdate.Act
import dev.dkk115.coy.model.ComputerUpdate.Stand
import dev.dkk115.coy.model.ComputerUpdate.WaitsFor
import dev.dkk115.coy.model.Damage
import dev.dkk115.coy.model.FileRef
import dev.dkk115.coy.model.From
import dev.dkk115.coy.model.Home
import dev.dkk115.coy.model.ModelsRead
import dev.dkk115.coy.model.NoWay
import dev.dkk115.coy.model.Reading
import dev.dkk115.coy.model.Uncompacted
import dev.dkk115.coy.store.Passing
import dev.dkk115.coy.telling.FileNote
import dev.dkk115.coy.telling.Notifications
import dev.dkk115.coy.telling.Stay
import dev.dkk115.coy.ui.conversation.ConversationScreen
import dev.dkk115.coy.ui.conversation.Mending
import dev.dkk115.coy.ui.conversation.ModelsDetail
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
import dev.dkk115.coy.ui.parts.LocalShots
import dev.dkk115.coy.ui.parts.ModelPages
import dev.dkk115.coy.ui.parts.Shots
import dev.dkk115.coy.ui.request.RequestActions
import dev.dkk115.coy.ui.request.RequestAwaited
import dev.dkk115.coy.ui.request.RequestScreen
import dev.dkk115.coy.ui.settings.AboutScreen
import dev.dkk115.coy.ui.settings.ComputerActions
import dev.dkk115.coy.ui.settings.ComputerFacts
import dev.dkk115.coy.ui.settings.ComputerScreen
import dev.dkk115.coy.ui.settings.ComputerUpdating
import dev.dkk115.coy.ui.settings.Licence
import dev.dkk115.coy.ui.settings.LicenceScreen
import dev.dkk115.coy.ui.settings.NamedUpdating
import dev.dkk115.coy.ui.settings.NewsDetail
import dev.dkk115.coy.ui.settings.ReceivingScreen
import dev.dkk115.coy.ui.settings.SettingsActions
import dev.dkk115.coy.ui.settings.SettingsScreen
import dev.dkk115.coy.ui.settings.Updating
import dev.dkk115.coy.ui.settings.read
import dev.dkk115.coy.ui.side.SideActions
import dev.dkk115.coy.ui.side.SideScreen
import dev.dkk115.coy.ui.side.SideShown
import dev.dkk115.coy.ui.side.Unasked
import dev.dkk115.coy.ui.side.whoAnswers
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.CoyTheme
import dev.dkk115.coy.ui.theme.LocalMotion
import dev.dkk115.coy.ui.theme.Look
import dev.dkk115.coy.update.News
import dev.dkk115.coy.update.Offer
import dev.dkk115.coy.update.Unknown
import dev.dkk115.coy.update.Update
import kotlinx.coroutines.Dispatchers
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
import dev.dkk115.coy.update.Trouble as UpdateTrouble

/** A screen in the state that [Shown] tells; true on a tablet. */
typealias Screen = @Composable (Shown, Boolean) -> Unit

/** A sheet, whose content is what is looked at. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun Sheet(content: @Composable () -> Unit) {
    ModalBottomSheet(
        {},
        sheetState = rememberBottomSheetState(SheetValue.Hidden, enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded)),
        containerColor = if (Coy.colors.dark) Coy.colors.band else Coy.colors.base,
        scrimColor = Coy.colors.scrim,
        dragHandle = null,
    ) { content() }
}

/** A phone in somebody's hand, as they have set it. */
data class Held(val size: String, val language: String, val dark: Boolean, val font: Float) {
    private val screen =
        when (size) {
            "small" -> "w360dp-h640dp-xhdpi"
            "large" -> "w412dp-h915dp-xhdpi"
            "side" -> "w780dp-h360dp-land-xhdpi"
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
            CompositionLocalProvider(LocalMotion provides false, LocalClock provides { Shown.NOW }, LocalShots provides Shots(Dispatchers.Unconfined)) {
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
            Panes({ HomeScreen(home, taskOf(home), HomeActions(), chosen = shown.home.takeIf { chosen }) }, content)
        }

        private fun home(state: Shown.() -> Home): Screen = { shown, wide ->
            val home = remember { shown.state() }
            if (wide) Panes({ HomeScreen(home, taskOf(home), HomeActions()) }) { Beside() } else HomeScreen(home, taskOf(home), HomeActions())
        }

        private val newer =
            Offer(
                "0.16.0",
                26_300_000,
                "",
                null,
                listOf(
                    News(
                        "0.16.0",
                        "### New\n\n- The phone goes back to a message, and goes on from it in a new conversation (#75)\n\n### Fixed\n\n- A copy (#76)",
                    ),
                    News("0.15.1", "### Fixed\n\n- What a file has changed is readable at the largest text size (#74)"),
                ),
            )

        private fun about(state: Update, metered: Boolean = false): Screen = { _, _ ->
            AboutScreen("0.15.0", {}, {}, updating = Updating(state, "12:42", metered = metered))
        }

        private fun settings(
            locked: Boolean = false,
            lockable: Boolean = true,
            several: Boolean = false,
            updating: Updating? = null,
            theirs: ComputerUpdate? = null,
        ): Screen = { shown, _ ->
            val lines =
                remember {
                    shown.lines().let { if (several) it else it.take(1) }
                }
            val there = theirs?.let { listOf(NamedUpdating("a", shown.name, ComputerUpdating(it))) }.orEmpty()
            SettingsScreen(lines, Look(), locked, lockable, "0.1.0", lockable, locked, SettingsActions(), updating = updating, theirs = there)
        }

        private fun licence(which: Licence): Screen = { _, _ ->
            val resources = LocalResources.current
            LicenceScreen(which.title, remember { which.read(resources) }, {})
        }

        private fun computer(asks: Boolean = false, facts: Shown.() -> ComputerFacts): Screen = { shown, _ ->
            val state = remember { shown.facts() }
            ComputerScreen(state, remember { TextFieldState(state.name) }, ComputerActions(), asks = asks)
        }

        private const val OURS = "0.25.0"
        private const val NEXT = "0.26.0"
        private val WAITS =
            ComputerUpdate(
                OURS,
                Stand.Ready,
                NEXT,
                restarts = true,
                waitsFor = WaitsFor.Tasks,
                tasks = 2,
                acts = setOf(Act.Stop, Act.RestartNow),
            )

        private fun updating(update: ComputerUpdate, away: Boolean = false): Screen =
            computer { ComputerFacts(name, null, OURS, null, firstConnected, updating = ComputerUpdating(update, "12:42", away, restarting = away)) }

        /** Home with something at its top that only its caller knows. */
        private fun noted(trouble: BookTrouble? = null, networkRefused: Boolean = false, state: Shown.() -> Home): Screen = { shown, wide ->
            val home = remember { shown.state() }
            val list = @Composable { HomeScreen(home, taskOf(home), HomeActions(), trouble = trouble, networkRefused = networkRefused) }
            if (wide) Panes(list) { Beside() } else list()
        }

        private fun pairing(
            sight: Sight = Sight.On,
            refused: Boolean = false,
            notes: Boolean = false,
            cable: Boolean = false,
            byCable: Boolean = false,
            state: Shown.() -> Pairing,
        ): Screen = { shown, _ ->
            PairingScreen(remember { shown.state() }, sight, refused, notes, PairingActions(), cable = cable, byCable = byCable) { SeenCode(it) }
        }

        private fun talk(typed: String = "", state: Shown.() -> Talk): Screen = { shown, wide ->
            val field = remember { TextFieldState(typed) }
            val talk = remember { shown.state() }
            Open(shown, wide) { ConversationScreen(talk, field, TalkActions(back = {}.takeIf { !wide })) }
        }

        /** The same while the person types. */
        private fun typing(typed: String = "", state: Shown.() -> Talk): Screen = { shown, wide -> OverKeyboard { talk(typed, state)(shown, wide) } }

        /** The chat beside the conversation. */
        private fun side(typed: Shown.() -> String = { "" }, state: Shown.() -> SideShown): Screen = { shown, wide ->
            val field = remember { TextFieldState(shown.typed()) }
            val beside = remember { shown.state() }
            Open(shown, wide) { SideScreen(beside, field, SideActions()) }
        }

        /** Who answers there, over the chat. */
        private fun sideModels(models: Shown.() -> ModelsRead, state: Shown.() -> SideShown): Screen = { shown, wide ->
            val beside = remember { shown.state() }
            val resources = LocalResources.current
            Open(shown, wide) { SideScreen(beside, remember { TextFieldState() }, SideActions()) }
            Sheet { ModelPages(resources.whoAnswers(beside.chat, shown.models()), {}, {}) }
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
            Sheet {
                UsageDetail(
                    talk.conversation?.about?.use,
                    talk.conversation?.about?.cache,
                    talk.conversation?.about?.plan,
                    asked,
                    UsageActions(),
                    sized = sized,
                    tight = tight,
                )
            }
        }

        /** The same conversation with its prompt cache in this state. */
        private fun Talk.cached(cache: Cache): Talk = copy(
            conversation =
                conversation?.run {
                    copy(state = Reading.Open, about = about?.run { copy(cache = cache.copy(again = use?.used.takeIf { cache.again != null })) })
                },
        )

        /** Gone, and the next message sends all of the context. How much that is, is what the conversation uses. */
        private val cold = Cache(gone = Cache.Gone.Expired, next = Cache.Next.Whole, again = "")

        private fun inMinutes(count: Int) = Shown.NOW + count * 60_000L

        /** The sheet of one of the steps, by its place, over the conversation. */
        private fun step(cell: Int, row: Int, state: Shown.() -> Talk): Screen = { shown, wide ->
            val talk = remember { shown.state() }
            Open(shown, wide) { ConversationScreen(talk, remember { TextFieldState() }, TalkActions(back = {}.takeIf { !wide })) }
            StepSheet((talk.cells[cell] as Cell.Steps).rows[row]) {}
        }

        /** The models to go on in, over the conversation that a limit has stopped. */
        private fun models(state: Shown.() -> ModelsRead): Screen = { shown, wide ->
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
            val list = @Composable { HomeScreen(home, taskOf(home), HomeActions(), questions = passing.questions, files = passing.traffic) }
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

        @Composable
        private fun Over(content: @Composable () -> Unit) {
            Box(Modifier.fillMaxSize().background(Color(0xFF6E7F8D)))
            Sheet(content)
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
                "talk-senders" to talk { talkSenders() },
                "talk-compacting" to talk { talkCompacting() },
                "talk-cleared" to talk { talkCleared() },
                "talk-damaged" to talk { talkDone().damaged(Damage(true, Shown.NOW - 3_600_000)) },
                "talk-damaged-for-good" to talk { talkDone().damaged(Damage(false, null)).copy(mending = Mending.Failed) },
                "talk-uncompacted" to talk { talkDone().copy(usage = UsageAsked(uncompacted = Uncompacted("Overloaded: try again in a moment."))) },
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
                "side-empty" to side { sideEmpty() },
                "side-empty-typing" to { shown, wide -> OverKeyboard { side { sideEmpty() }(shown, wide) } },
                "side-three" to side { sideThree() },
                "side-sending" to side { sideSending() },
                "side-streaming" to side { sideStreaming() },
                "side-streaming-typing" to { shown, wide -> OverKeyboard { side({ sideTooLong }) { sideStreaming() }(shown, wide) } },
                "side-failed" to side { sideFailed() },
                "side-asked" to side { sideAsked() },
                "side-question" to side { sideQuestion() },
                "side-asked-typing" to { shown, wide -> OverKeyboard { side { sideAsked() }(shown, wide) } },
                "side-refused" to side({ sideTooLong }) { sideRefused() },
                "side-refused-typing" to { shown, wide -> OverKeyboard { side({ sideTooLong }) { sideRefused() }(shown, wide) } },
                "side-nobody" to side { sideNobody() },
                "side-away" to side({ sideTooLong }) { sideAway() },
                "side-old" to side { sideOld() },
                "side-unread" to side { sideUnread() },
                "side-models" to sideModels({ ModelsRead.Known(models) }) { sideThree() },
                "side-models-chosen" to sideModels({ ModelsRead.Known(models) }) { sideChosen() },
                "side-models-failed" to sideModels({ ModelsRead.Failed }) { sideThree() },
                "side-unasked" to talk("/btw") { talkPieces().copy(unasked = Unasked.Files) },
                "side-way-in" to talk { talkDone().copy(side = true) },
                "limit" to talk { talkLimit() },
                "limit-late" to talk { talkLimit(late = true) },
                "limit-refused" to talk { talkLimit(refused = NoWay.NotPlanned) },
                "limit-over" to talk { talkLimitOver() },
                "limit-left" to talk { talkLimitLeft() },
                "limit-models" to models { ModelsRead.Known(models) },
                "limit-models-none" to models { ModelsRead.Known(emptyList()) },
                "limit-models-failed" to models { ModelsRead.Failed },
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
                "request-asks" to request { requestCommandAsks() },
                "request-password" to request { requestPassword() },
                // The field has the keys as soon as the page is there.
                "request-password-keys" to { shown, wide -> OverKeyboard { request { requestPassword() }(shown, wide) } },
                "request-name" to request { requestName() },
                "request-deaf" to request { requestDeaf() },
                "talk-command-asks" to talk { talkCommandAsks() },
                "home-command-asks" to home { homeCommandAsks() },
                "request-decided" to request { requestDecided() },
                "request-awaited" to { shown, _ -> RequestAwaited(remember { shown.connecting().computers.first() }, {}) },
                "request-over" to request(open = false) { requestCommand() },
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
                "request-page" to request { requestPage() },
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
                "usage-compacting" to usage(asked = UsageAsked(compacts = true, compacting = true)) { talkPlan() },
                "cache-warm" to
                    usage(asked = UsageAsked(compacts = true)) {
                        talkPlan().cached(Cache(inMinutes(42), keeps = Cache.Keeps.Refresh(inMinutes(36)), refreshed = 3, act = Cache.Act.Stop))
                    },
                "cache-held" to
                    usage(asked = UsageAsked(compacts = true)) {
                        talkPlan().cached(Cache(inMinutes(42), keeps = Cache.Keeps.Held(Cache.Work.Refresh), refreshed = 3, act = Cache.Act.Resume))
                    },
                "cache-unkept" to
                    usage(asked = UsageAsked(compacts = true, unkept = true)) {
                        talkPlan().cached(Cache(inMinutes(42), keeps = Cache.Keeps.Compact(inMinutes(36)), act = Cache.Act.Stop))
                    },
                "cache-tidies" to
                    usage(asked = UsageAsked(compacts = true)) {
                        val due = Cache.Keeps.Tidy(inMinutes(33))
                        talkPlan().cached(Cache(inMinutes(42), keeps = due, refreshed = 3, act = Cache.Act.Stop, stopped = Cache.Stop.Off, held = true))
                    },
                "cache-front" to
                    usage(asked = UsageAsked(compacts = true)) {
                        val front = Cache.Front("11.8k", inMinutes(47))
                        val rewritten = Cache(gone = Cache.Gone.Rewritten, next = Cache.Next.AsIs, again = "33k", front = front)
                        talkPlan().cached(rewritten).run {
                            copy(
                                conversation =
                                    conversation?.let {
                                        it.copy(
                                            about = it.about?.copy(use = it.about.use?.copy(used = "33k", percent = 17, estimated = true)),
                                        )
                                    },
                            )
                        }
                    },
                "cache-last-minute" to
                    usage {
                        talkPlan().cached(
                            Cache(inMinutes(0) + 47_000, about = true, keeps = Cache.Keeps.Stopped(Cache.Stop.Quota)),
                        )
                    },
                "cache-ended" to usage { talkPlan().cached(cold.copy(endsAt = inMinutes(-25), next = Cache.Next.HeadEdits)) },
                "cache-ended-long-ago" to usage { talkLow().cached(cold.copy(endsAt = inMinutes(-26 * 60))) },
                "cache-other-model" to usage { talkPlan().cached(cold.copy(gone = Cache.Gone.Model)) },
                "cache-open" to usage { talkKey().cached(Cache(open = true)) },
                "cache-line" to talk { talkDone().cached(cold) },
                "cache-line-tidies" to talk { talkDone().cached(cold.copy(next = Cache.Next.HeadEdits)) },
                "cache-line-summary" to talk { talkDone().cached(cold.copy(next = Cache.Next.Held)) },
                "cache-line-steps" to talk { talkStepsDone().cached(cold.copy(gone = Cache.Gone.Model)) },
                "cache-line-typing" to typing("OK") { talkDone().cached(cold) },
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
                "computer-outside" to computer { ComputerFacts(name, null, "0.8.0", null, firstConnected, from = From.Outside) },
                "computer-update" to updating(ComputerUpdate(OURS, Stand.Offered, NEXT, acts = setOf(Act.Update, Act.Check))),
                "computer-update-coming" to updating(ComputerUpdate(OURS, Stand.Downloading, NEXT, percent = 43, restarts = true, acts = setOf(Act.Stop))),
                "computer-update-waits" to updating(WAITS),
                "computer-update-files" to updating(WAITS.copy(waitsFor = WaitsFor.Files, tasks = 0, acts = setOf(Act.Stop))),
                "computer-update-restarting" to updating(WAITS.copy(waitsFor = null, tasks = 0), away = true),
                "computer-update-rights" to updating(ComputerUpdate(OURS, Stand.NeedsRights, NEXT)),
                "computer-update-none" to updating(ComputerUpdate(OURS, Stand.Newest, checkedAt = 1, acts = setOf(Act.Check))),
                "computer-cable" to computer { ComputerFacts(name, null, "0.9.0", null, firstConnected, from = From.Cable) },
                "computer-away" to computer { ComputerFacts(name, LinkWords(gone, advice), null, "3분 전", firstConnected) },
                "computer-removed" to computer { ComputerFacts(name, LinkWords(gone, advice), null, "3분 전", firstConnected, mustPair = true) },
                "computer-removing" to computer(asks = true) { ComputerFacts(name, null, "0.3.21", null, firstConnected) },
                "about" to { _, _ -> AboutScreen("0.1.0", {}, {}) },
                "about-newest" to about(Update.Newest),
                "about-unread" to about(Update.Unread(Unknown.Limited)),
                "about-asking" to about(Update.Asking),
                "about-found" to about(Update.Found(newer), metered = true),
                "about-broke-off" to about(Update.Found(newer, UpdateTrouble.Offline)),
                "about-other-key" to about(Update.Found(newer, UpdateTrouble.OtherKey)),
                "about-refused" to about(Update.Found(newer, UpdateTrouble.Refused)),
                "about-fetching" to about(Update.Fetching(newer, 9_400_000)),
                "about-leave" to about(Update.NeedsLeave(newer)),
                "about-installing" to about(Update.Installing(newer)),
                "about-news" to
                    { _, _ ->
                        Box(Modifier.fillMaxSize().background(Coy.colors.scrim), Alignment.BottomCenter) {
                            Box(Modifier.background(if (Coy.colors.dark) Coy.colors.band else Coy.colors.base)) { NewsDetail(newer.news) {} }
                        }
                    },
                "settings-newer" to settings(updating = Updating(Update.Found(newer))),
                "settings-newer-there" to
                    settings(
                        updating = Updating(Update.Found(newer)),
                        theirs = ComputerUpdate(OURS, Stand.Offered, NEXT, tasks = 1, acts = setOf(Act.Update)),
                    ),
                "home-newer" to
                    { shown, _ ->
                        val home = remember { shown.busy() }
                        HomeScreen(home, taskOf(home), HomeActions(), newer = true, renewed = "0.15.0")
                    },
                "licence" to licence(Licence.Parts),
                "licence-crates" to licence(Licence.Crates),
                "licence-mozilla" to licence(Licence.Mozilla),
                "locked" to { _, _ -> LockScreen({}) },
                "welcome" to { _, _ -> WelcomeScreen({}) },
                "welcome-damaged" to { _, _ -> WelcomeScreen({}, trouble = BookTrouble.Damaged) },
                "welcome-newer" to { _, _ -> WelcomeScreen({}, trouble = BookTrouble.Newer) },
                "pair-scanning" to pairing { Pairing.Scanning() },
                "pair-other" to pairing { Pairing.Scanning(other = true) },
                "pair-cable" to pairing(byCable = true) { Pairing.Scanning() },
                "pair-cable-on" to pairing(cable = true) { Pairing.Scanning() },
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
            ) + COMPOSER + CONFIG + HOOKS + FOLDERS

        /** Each on every phone and tablet, light and dark, in Korean and German, with text of the usual size and of twice that. */
        private val every =
            listOf("small", "large", "tablet").flatMap { size ->
                listOf("ko", "de").flatMap { language ->
                    listOf(true, false).flatMap { dark -> listOf(1f, 2f).map { font -> Held(size, language, dark, font) } }
                }
            }

        /** What goes wrong goes wrong here first: the least room for the longest words, and the most room. */
        private val corners = listOf(Held("small", "de", dark = true, font = 2f), Held("tablet", "ko", dark = false, font = 1f))

        /** A phone that lies on its side has the least height, and the keyboard takes more than half of that. */
        private val side = listOf(Held("side", "de", dark = true, font = 1f), Held("side", "ko", dark = false, font = 2f))

        @JvmStatic
        @ParameterizedRobolectricTestRunner.Parameters(name = "{0}-{1}")
        fun all(): List<Array<Any>> {
            val phones = if (System.getProperty("coy.pictures") == null) corners else every
            val written = { screen: String -> screen in COMPOSER || screen.startsWith("side-") || screen.startsWith("hooks-ask") }
            val all = SCREENS.keys.flatMap { screen -> (if (written(screen)) phones + side else phones).map { screen to it } }
            // One that is not wanted costs a whole activity if it is only skipped. Of none at all the runner makes an error.
            val only = Regex(System.getProperty("coy.picture").orEmpty())
            return all
                .filter { (screen, held) ->
                    only.containsMatchIn("$screen-$held")
                }.ifEmpty { all.take(1) }
                .map { (screen, held) -> arrayOf(screen, held) }
        }
    }
}
