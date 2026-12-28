package dev.dkk115.coy.ui

import android.os.Looper
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipe
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.ExperimentalRoborazziApi
import com.github.takahirom.roborazzi.captureScreenRoboImage
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.core.Answer
import dev.dkk115.coy.core.Ending
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.add
import dev.dkk115.coy.core.FakeCore.Companion.reply
import dev.dkk115.coy.core.FakeCore.Companion.request
import dev.dkk115.coy.core.FakeCore.Companion.rowsAt
import dev.dkk115.coy.core.FakeCore.Companion.session
import dev.dkk115.coy.core.FakeCore.Companion.state
import dev.dkk115.coy.core.FakeCore.Companion.stepItem
import dev.dkk115.coy.core.FakeCore.Companion.steps
import dev.dkk115.coy.core.Model
import dev.dkk115.coy.core.ModelChoice
import dev.dkk115.coy.core.PhoneUpdate
import dev.dkk115.coy.core.Provider
import dev.dkk115.coy.core.RowContent
import dev.dkk115.coy.core.RowItem
import dev.dkk115.coy.core.SideAnswerer
import dev.dkk115.coy.core.SideEdit
import dev.dkk115.coy.core.SideExchange
import dev.dkk115.coy.core.SideInfo
import dev.dkk115.coy.core.SideState
import dev.dkk115.coy.core.SideTrouble
import dev.dkk115.coy.core.SideWhy
import dev.dkk115.coy.core.StepState
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.store.Piece
import dev.dkk115.coy.store.Slot
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowSystemClock
import java.io.File
import java.time.Duration

/** The chat beside a task, as a person uses it, over a core that a test plays. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w412dp-h915dp-xhdpi")
class SideTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private val core = FakeCore()
    private val app get() = ApplicationProvider.getApplicationContext<CoyApp>()
    private val a = SessionRef("pc", "a")
    private val moon = SideAnswerer(ModelChoice("openai", "moon", null), "Moon")
    private val info = SideInfo(null, isRead = true, supported = true, null, moon, null, null, cached = false)
    private var held = 0

    @Before
    fun connect() {
        core.onModels = {
            listOf(
                Provider("openai", "ChatGPT", listOf(Model("moon", "Moon", listOf("high", "max"), "high"), Model("sun", "Sun", listOf("high"), "high"))),
                Provider("acp-other", "Another program", listOf(Model("x", "X", emptyList(), null))),
                Provider("anthropic", "Claude", listOf(Model("haiku", "Haiku", emptyList(), null))),
            )
        }
        rule.runOnUiThread { app.cores.add("pc", "Office", way = core.way) }
        rule.waitForIdle()
        core.online()
        core.sessions(add(0, session("a", "Release")))
        settle()
        press("Release")
        core.rows("a", rowsAt(0, 0, reply("1", "Hello there")), state = state())
        until("the conversation") { shows("Hello there") }
    }

    private fun settle() = repeat(3) {
        shadowOf(Looper.getMainLooper()).idle()
        rule.waitForIdle()
        rule.mainClock.advanceTimeBy(300)
    }

    private fun until(what: String, there: () -> Boolean) = rule.waitUntil(what, 5_000) {
        shadowOf(Looper.getMainLooper()).idle()
        there()
    }

    private fun shows(text: String) = rule.onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty()

    private fun offers(says: String) = rule.onAllNodesWithContentDescription(says).fetchSemanticsNodes().isNotEmpty()

    private fun press(text: String) {
        rule.onAllNodesWithText(text, substring = true).onLast().performClick()
        settle()
    }

    private fun touch(says: String) {
        rule.onNodeWithContentDescription(says).performClick()
        settle()
    }

    private fun back() {
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        settle()
    }

    private val field get() = rule.onNode(hasSetTextAction())

    private val message get() = app.drafts.message(a).text.toString()
    private val typed get() = app.drafts.sideChat(a).text.toString()

    private fun write(text: String) {
        field.performTextInput(text)
        settle()
    }

    private fun exchange(id: String, answer: String, state: SideState = SideState.DONE, trouble: SideTrouble? = null) =
        SideExchange(id, "$id?", 1L, answer, state, trouble, "Moon")

    private fun taken(update: PhoneUpdate) {
        core.tell(update)
        settle()
    }

    /** All that there is, as the first word of a watch. */
    private fun chat(vararg all: SideExchange, info: SideInfo = this.info) {
        held = all.size
        taken(PhoneUpdate.SideChat("a", true, listOf(SideEdit.Splice(0u, 0u, all.toList())), info))
    }

    /** One more. */
    private fun begins(one: SideExchange, info: SideInfo = this.info) {
        taken(PhoneUpdate.SideChat("a", false, listOf(SideEdit.Splice(held.toUInt(), 0u, listOf(one))), info))
        held++
    }

    /** The last one as it is now. */
    private fun last(one: SideExchange) = taken(PhoneUpdate.SideChat("a", false, listOf(SideEdit.Replace((held - 1).toUInt(), one)), info))

    private fun beside(vararg all: SideExchange, info: SideInfo = this.info) {
        touch("Open the side chat")
        chat(*all, info = info)
    }

    @Test
    fun `it is watched only while it is on the screen and the app in front`() {
        assertFalse(core.asked.any { it == "watch a" })
        beside()
        until("who answers") { shows("Moon answers from the record of this conversation.") }
        assertEquals("watch a", core.asked.last { it.endsWith("watch a") })
        rule.activityRule.scenario.moveToState(Lifecycle.State.CREATED)
        settle()
        assertEquals("unwatch a", core.asked.last { it.endsWith("watch a") })
        rule.activityRule.scenario.moveToState(Lifecycle.State.RESUMED)
        settle()
        assertEquals("watch a", core.asked.last { it.endsWith("watch a") })
        back()
        assertEquals("unwatch a", core.asked.last { it.endsWith("watch a") })
        assertTrue("it lies over the conversation", shows("Hello there"))
    }

    @Test
    fun `a question goes to the side chat alone, and its answer is copied or put behind the message`() {
        write("Then do this:")
        beside()
        write("why?")
        touch("Send")
        assertEquals("beside a why?", core.asked.last())
        assertEquals("", typed)
        chat(info = info.copy(sending = "why?"))
        until("the question") { shows("why?") }
        chat(exchange("why", "Because of **the gate**."))
        until("the answer") { shows("Because of the gate.") }
        press("Put into the message")
        until("the conversation") { shows("Hello there") }
        assertEquals("Then do this:\n\nBecause of **the gate**.", message)
        assertTrue("nothing of it was sent", core.asked.none { it.startsWith("send") })
        back()
        assertTrue("and the side chat is left", shows("Release") && !shows("Because"))
    }

    @Test
    fun `what is typed stays, and a question that is refused comes back before it with the reason over it`() {
        beside()
        write("half a")
        back()
        assertEquals("", message)
        beside(exchange("x", "So."))
        assertEquals("half a", typed)
        core.tell(PhoneUpdate.SideRefused("a", "a long one", SideTrouble(SideWhy.TOO_LONG, null)))
        settle()
        assertEquals("a long one\n\nhalf a", typed)
        rule.onNodeWithText("The question is too long for this model. Shorten it, or choose another model.").assertIsDisplayed()
        field.performTextReplacement("short")
        settle()
        assertTrue("it is read while the question is shortened", shows("too long for this model"))
        touch("Send")
        assertEquals("beside a short", core.asked.last())
        assertFalse("it is about the one before", shows("too long for this model"))
    }

    private fun top(text: String) = rule.onNodeWithText(text, substring = true).fetchSemanticsNode().boundsInRoot.top

    @Test
    fun `an answer that grows is followed at the end, and nothing moves for whoever reads further up`() {
        val long = List(40) { "Line $it of the first answer.\n\n" }.joinToString("")
        beside(exchange("one", long))
        begins(exchange("two", "Begin", SideState.RUNNING))
        until("the beginning") { shows("Begin") }
        rule.onNodeWithText("Begin").assertIsDisplayed()
        val more = "Begin" + List(30) { "\n\nPiece $it." }.joinToString("")
        last(exchange("two", more, SideState.RUNNING))
        until("its end") { shows("Piece 29.") }
        rule.onNodeWithText("Piece 29.").assertIsDisplayed()
        rule.onNode(SemanticsMatcher.keyIsDefined(SemanticsActions.ScrollToIndex)).performTouchInput { swipe(center, center + Offset(0f, 300f), 600) }
        settle()
        val seen = (0 until 30).first { shows("Piece $it.") }
        val before = top("Piece $seen.")
        last(exchange("two", "$more\n\nAnd one more.", SideState.RUNNING))
        assertEquals("while it grows", before, top("Piece $seen."), 0.5f)
        last(exchange("two", "$more\n\nAnd one more."))
        assertEquals("when it has ended", before, top("Piece $seen."), 0.5f)
        assertFalse(shows("And one more."))
        press("Jump to the end")
        until("the end") { shows("And one more.") }
    }

    @Test
    fun `the end of an answer moves nothing, for its buttons have their room before`() {
        // More than the screen has room for: whatever grows at the end pushes the rest up.
        beside(exchange("one", List(40) { "Line $it.\n\n" }.joinToString("")))
        begins(exchange("two", "Second.", SideState.RUNNING))
        until("the answer") { shows("Second.") }
        val before = top("Second.")
        last(exchange("two", "Second."))
        until("its buttons") { shows("Put into the message") }
        assertEquals(before, top("Second."), 0.5f)
    }

    @Test
    fun `an answer on its way is stopped, also before the computer has taken the question`() {
        beside()
        write("why?")
        touch("Send")
        until("the question, before the library has said a word") { shows("why?") && !offers("Send") }
        chat(info = info.copy(sending = "why?"))
        touch("Stop")
        assertFalse("there is nothing yet that it could stop", core.asked.contains("side stop a"))
        chat(exchange("why", "", SideState.RUNNING))
        until("the stop") { core.asked.contains("side stop a") }
        last(exchange("why", "Bec", SideState.STOPPED))
        until("that it stopped") { shows("Stopped") && shows("Bec") }
        press("Try again")
        assertEquals("beside a why?", core.asked.last())
    }

    @Test
    fun `a failure says why, in the provider's words too, and is tried again beside what is typed`() {
        beside(
            exchange("why", "", SideState.FAILED, SideTrouble(SideWhy.OTHER, "401 no such key")),
            exchange("how", "Long", SideState.FAILED, SideTrouble(SideWhy.CUT_OFF, null)),
        )
        for (words in listOf("The model could not answer.", "401 no such key", "The answer was too long and was cut off.")) assertTrue(words, shows(words))
        write("and")
        rule.onAllNodesWithText("Try again").onFirst().performClick()
        settle()
        assertEquals("beside a why?", core.asked.last())
        assertEquals("and", typed)
    }

    @Test
    fun `the line at the top says how far the agent is, and leads to what waits for the person`() {
        val all = listOf(stepItem("Read", StepState.DONE), stepItem("Write", StepState.IN_HAND), stepItem("Publish"))
        core.rows("a", state = state(working = true, steps = steps(null to all)))
        beside(exchange("x", "So."))
        until("the step") { shows("Steps done: 1 of 3, Write") }
        press("Steps done: 1 of 3, Write")
        assertTrue("all of them are a touch away", rule.onAllNodesWithText("Publish", useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty())
        rule.runOnUiThread {
            (org.robolectric.shadows.ShadowDialog.getLatestDialog() as androidx.activity.ComponentDialog)
                .onBackPressedDispatcher
                .onBackPressed()
        }
        settle()
        core.tell(PhoneUpdate.Requests(listOf(request("r", "a"))))
        until("the request") { shows("Waiting for approval") }
        press("Waiting for approval")
        until("its page") { shows("Approval: Run a command") }
        assertEquals("nobody sees the chat now", "unwatch a", core.asked.last { it.endsWith("watch a") })
        ShadowSystemClock.advanceBy(Duration.ofSeconds(1))
        settle()
        press("Allow just once".takeIf(::shows) ?: "Allow")
        assertEquals(listOf("r" to Answer.Allow), core.answers)
        until("the side chat again") { shows("So.") && !shows("Waiting for approval") }
        assertEquals("watch a", core.asked.last { it.endsWith("watch a") })
        val end = RowItem("e", null, RowContent.TurnEnd(Ending.DONE, 5_000u, null, null, null))
        core.rows("a", rowsAt(1, 0, end), state = state())
        until("the end") { shows("Task finished") }
    }

    @Test
    fun `a model is chosen for all side chats without an effort, Coy's choice comes first`() {
        beside(exchange("x", "So."))
        touch("Show more")
        press("Select model")
        until("the providers") { shows("ChatGPT") }
        assertTrue(shows("The model that answers in every side chat") && shows("Chosen by Coy (Moon)"))
        assertFalse("one that needs its tools", shows("Another program"))
        press("Chosen by Coy (Moon)")
        assertTrue("it holds already", core.asked.none { it.startsWith("side model") })
        touch("Show more")
        press("Select model")
        until("the providers") { shows("ChatGPT") }
        core.onSideModel = { SideTrouble(SideWhy.OTHER, "no") }
        press("ChatGPT")
        press("Sun")
        assertEquals("side model ${ModelChoice("openai", "sun", null)}", core.asked.last())
        assertTrue("it says that it was refused, and stays", shows("The model couldn") && shows("Sun"))
        core.onSideModel = { null }
        press("Sun")
        assertFalse(shows("ChatGPT"))
        chat(exchange("x", "So."), info = info.copy(chosen = SideAnswerer(ModelChoice("openai", "sun", null), "Sun")))
        touch("Show more")
        press("Select model")
        until("that another one steps in") { shows("Sun is not available at the moment, so Moon answers.") }
        press("Chosen by Coy")
        assertEquals("side model null", core.asked.last())
    }

    @Test
    fun `clearing asks first`() {
        beside(exchange("x", "So."))
        touch("Show more")
        press("Clear")
        assertTrue(shows("All questions and answers in this side chat are deleted."))
        assertFalse(core.asked.contains("side clear a"))
        press("Cancel")
        assertFalse(core.asked.contains("side clear a"))
        touch("Show more")
        press("Clear")
        core.onSideClear = { SideTrouble(SideWhy.OTHER, null) }
        rule.onAllNodesWithText("Clear").onLast().performClick()
        settle()
        assertTrue(core.asked.contains("side clear a"))
        assertTrue(shows("The side chat could not be changed."))
        touch("Close")
        assertFalse(shows("The side chat could not be changed."))
        chat()
        until("the empty page") { shows("Questions about the work") }
    }

    @Test
    fun `a question written behind btw is on its way at once, and one alone opens the page`() {
        write("/BTW why this\nfile? ")
        touch("Send")
        assertTrue(core.asked.contains("beside a why this\nfile?"))
        chat(info = info.copy(sending = "why this\nfile?"))
        until("the page") { shows("Side chat") && shows("why this\nfile?") }
        assertEquals("" to "", message to typed)
        back()
        write("/side")
        touch("Send")
        until("the page") { shows("Side chat") }
        back()
        for (words in listOf("/btwx why", "so /btw why")) {
            write(words)
            touch("Send")
            until(words) { core.asked.contains("send a $words") }
        }
        assertEquals("only the first was a question", 1, core.asked.count { it.startsWith("beside") })
    }

    @Test
    fun `with files a question stays where it is and never reaches the agent`() {
        rule.runOnUiThread { app.attaching.giveBack(Slot.Talk(a), listOf(Piece("p", "notes.txt", landed = true))) }
        write("/btw why?")
        touch("Send")
        rule.onNodeWithText("The side chat takes no files. Remove them, then send the question again.").assertIsDisplayed()
        assertEquals("/btw why?", message)
        assertTrue(core.asked.none { it.startsWith("send") || it.startsWith("beside") })
        field.performTextReplacement("/btw")
        settle()
        assertFalse(shows("takes no files"))
        touch("Send")
        until("the page") { shows("Side chat") }
        assertEquals("the file waits for its message", 1, app.attaching.all.value[Slot.Talk(a)]?.size)
    }

    @Test
    fun `before there is a task there is nothing to ask about`() {
        back()
        rule.onNodeWithContentDescription("New task").performTextInput("/btw why?")
        settle()
        touch("Start")
        assertTrue(shows("Send a message first, then try /btw."))
        assertTrue("no task was begun", core.names.isEmpty() && app.outbox.all.value.isEmpty())
        rule.onNodeWithContentDescription("New task").performTextReplacement("why?")
        settle()
        assertFalse(shows("Send a message first"))
    }

    @Test
    fun `a computer without side chats says so once, and then nothing leads there`() {
        beside(info = info.copy(isRead = false, supported = false, answers = null))
        val old = "Coy on the computer is too old for the side chat. Update it there."
        until("the word") { shows(old) }
        assertEquals("there is nothing to write in", 0, rule.onAllNodes(hasSetTextAction()).fetchSemanticsNodes().size)
        back()
        assertFalse(offers("Open the side chat"))
        touch("Show more")
        assertFalse(shows("Side chat"))
        press("Rename")
        press("Cancel")
        write("/btw why?")
        touch("Send")
        rule.onNodeWithText(old).assertIsDisplayed()
        assertEquals("/btw why?", message)
        assertTrue(core.asked.none { it.startsWith("send") || it.startsWith("beside") })
        // It is updated, and connects again as another version.
        core.away()
        core.tell(PhoneUpdate.Link(dev.dkk115.coy.core.LinkState.Online(FakeCore.INFO.copy(version = "1.1.0"))))
        settle()
        assertTrue(offers("Open the side chat"))
    }

    @Test
    fun `while the computer is away the answers stay, and the field waits`() {
        beside(exchange("x", "So."), info = info.copy(tokens = "37.5k", cached = true))
        assertTrue(shows("Next question: about 37.5k tokens, most of it cached"))
        core.away()
        settle()
        write("later")
        assertTrue(shows("So.") && shows("Not connected"))
        rule.onNodeWithContentDescription("Send").assertIsNotEnabled()
        assertFalse("nothing can be changed there", offers("Show more"))
        core.online()
        settle()
        rule.onNodeWithContentDescription("Send").assertIsEnabled()
        assertEquals("later", typed)
    }

    @Test
    fun `when nobody can answer the person hears what to do`() {
        beside(info = info.copy(answers = null))
        assertTrue(shows("No model can answer at the moment. Sign in to a provider on the computer, or choose another model."))
        write("why?")
        rule.onNodeWithContentDescription("Send").assertIsNotEnabled()
        press("Select model")
        until("the models") { shows("ChatGPT") }
    }

    @Test
    fun `what cannot be read is read again on a press`() {
        beside(info = info.copy(isRead = false, answers = null, trouble = SideTrouble(SideWhy.OTHER, "disk")))
        assertTrue(shows("The side chat could not be loaded.") && shows("disk"))
        val before = core.asked.count { it == "watch a" }
        press("Try again")
        assertEquals(before + 1, core.asked.count { it == "watch a" })
    }

    private fun announced() = rule
        .onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsProperties.LiveRegion))
        .fetchSemanticsNodes()
        .mapNotNull { it.config.getOrNull(SemanticsProperties.ContentDescription)?.firstOrNull() }
        .filter { it.startsWith("Answer:") }

    @Test
    fun `a screen reader hears question and answer, and an answer once when it has ended`() {
        beside(exchange("why", "So."))
        rule.onNodeWithContentDescription("Question: why?").assertIsDisplayed()
        assertTrue(offers("Answer"))
        assertEquals("nobody has waited for this one", emptyList<String>(), announced())
        begins(exchange("how", "", SideState.RUNNING))
        last(exchange("how", "By **hand**", SideState.RUNNING))
        assertEquals("while it grows", emptyList<String>(), announced())
        core.tell(PhoneUpdate.SideChat("a", false, listOf(SideEdit.Replace(1u, exchange("how", "By **hand**."))), info))
        until("the word, not ${announced()}") { announced() == listOf("Answer: By hand.") }
        rule.mainClock.advanceTimeBy(3_000)
        settle()
        assertEquals("and it is gone again", emptyList<String>(), announced())
    }
}

/** On a phone with little room the way in is the first entry of the menu, and everything of the page has room. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w320dp-h568dp-xhdpi", fontScale = 2f)
class SmallSideTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private val core = FakeCore()
    private val app get() = ApplicationProvider.getApplicationContext<CoyApp>()

    private fun settle() = repeat(3) {
        shadowOf(Looper.getMainLooper()).idle()
        rule.waitForIdle()
        rule.mainClock.advanceTimeBy(300)
    }

    @OptIn(ExperimentalRoborazziApi::class)
    @Test
    fun `the way in is in the menu, and field and answer are seen over the keyboard`() {
        rule.runOnUiThread { app.cores.add("pc", "Office", way = core.way) }
        rule.waitForIdle()
        core.online()
        core.sessions(add(0, session("a", "Release")))
        settle()
        rule.runOnUiThread { app.going.value = Place.Talk(SessionRef("pc", "a")) }
        settle()
        core.rows("a", rowsAt(0, 0, reply("1", "Hello")), state = state())
        settle()
        assertEquals(0, rule.onAllNodesWithContentDescription("Open the side chat").fetchSemanticsNodes().size)
        rule.onNodeWithContentDescription("Show more").performClick()
        settle()
        val entries = listOf("Side chat", "Set a goal").map { rule.onNodeWithText(it).fetchSemanticsNode().boundsInRoot.top }
        assertTrue("it is the first", entries[0] < entries[1])
        rule.onNodeWithText("Side chat").performClick()
        settle()
        val moon = SideAnswerer(ModelChoice("openai", "moon", null), "Moon")
        val info = SideInfo(null, isRead = true, supported = true, null, moon, null, "37.5k", cached = true)
        val one = SideExchange("x", "why?", 1L, "So.", SideState.DONE, null, "Moon")
        core.tell(PhoneUpdate.SideChat("a", true, listOf(SideEdit.Splice(0u, 0u, listOf(one))), info))
        settle()
        rule.runOnUiThread { rule.activity.keyboard(520) }
        settle()
        System.getProperty("coy.pictures")?.let { captureScreenRoboImage(File(it, "side-320-en-light-200.png").path) }
        rule.onNodeWithText("So.").assertIsDisplayed()
        rule.onNode(hasSetTextAction()).assertIsDisplayed()
        val arrow = rule.onNodeWithContentDescription("Send").fetchSemanticsNode()
        assertTrue("${arrow.boundsInRoot}", arrow.boundsInRoot.width >= 96 && arrow.boundsInRoot.height >= 96)
        for (says in listOf("Copy response")) {
            val box = rule.onNodeWithContentDescription(says).fetchSemanticsNode()
            assertTrue("$says ${box.size}", box.size.width >= 96 && box.size.height >= 96)
        }
    }
}
