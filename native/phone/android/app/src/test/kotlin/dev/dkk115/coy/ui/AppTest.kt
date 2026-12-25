package dev.dkk115.coy.ui

import android.os.Looper
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.click
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeDown
import androidx.test.core.app.ApplicationProvider
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.core.Answer
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.add
import dev.dkk115.coy.core.FakeCore.Companion.person
import dev.dkk115.coy.core.FakeCore.Companion.reply
import dev.dkk115.coy.core.FakeCore.Companion.request
import dev.dkk115.coy.core.FakeCore.Companion.row
import dev.dkk115.coy.core.FakeCore.Companion.rowsAt
import dev.dkk115.coy.core.FakeCore.Companion.session
import dev.dkk115.coy.core.FakeCore.Companion.state
import dev.dkk115.coy.core.PhoneUpdate
import dev.dkk115.coy.core.Question
import dev.dkk115.coy.core.Request
import dev.dkk115.coy.core.RequestKind
import dev.dkk115.coy.core.SessionEdit
import dev.dkk115.coy.model.RequestRef
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.store.Drafts
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowSystemClock
import java.time.Duration
import dev.dkk115.coy.core.Choice as CoreChoice

/** The app as it is, over a core that a test plays: what a person does, and what comes of it. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h640dp-xhdpi")
class AppTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private val core = FakeCore()
    private val app get() = ApplicationProvider.getApplicationContext<CoyApp>()

    @Before
    fun connect() {
        rule.runOnUiThread { app.cores.add("pc", "Office", way = core.way) }
        rule.waitForIdle()
        tell { online() }
    }

    private fun tell(news: FakeCore.() -> Unit) {
        core.news()
        settle()
    }

    private fun settle() {
        repeat(3) {
            shadowOf(Looper.getMainLooper()).idle()
            rule.waitForIdle()
        }
    }

    /** The cards take a touch only once they have lain still. */
    private fun pause(ms: Long) {
        ShadowSystemClock.advanceBy(Duration.ofMillis(ms))
        settle()
    }

    private fun ask(vararg requests: Request) = PhoneUpdate.Requests(requests.toList())

    private fun until(what: String, there: () -> Boolean) = rule.waitUntil(what, 5_000) {
        shadowOf(Looper.getMainLooper()).idle()
        there()
    }

    private fun shows(text: String) = rule.onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty()

    @Test
    fun `a card that has just come takes no touch, and then exactly one answer`() {
        tell {
            sessions(add(0, session("a", "Release")))
            tell(ask(request("r", "a")))
        }
        rule.onNodeWithText("Allow").performTouchInput { click() }
        settle()
        assertEquals("the finger was on its way to something else", emptyList<Any>(), core.answers)
        pause(400)
        core.onAnswer = { FakeCore.forever() }
        rule.onNodeWithText("Allow").performTouchInput {
            click()
            click()
        }
        settle()
        assertEquals(listOf("r" to Answer.Allow), core.answers)
        rule.onNodeWithText("Allowed").assertIsDisplayed()
        assertEquals("there is nothing left to be tapped", 0, rule.onAllNodesWithText("Deny").fetchSemanticsNodes().size)
    }

    @Test
    fun `a card that another one pushes away takes no touch until it lies still`() {
        tell {
            sessions(add(0, session("a", "Release"), session("b", "Fonts")))
            tell(ask(request("later", "a", at = 20)))
        }
        pause(1_000)
        // An older request comes in above it, just as the finger comes down.
        tell { tell(ask(request("older", "b", at = 10), request("later", "a", at = 20))) }
        rule.onAllNodesWithText("Allow")[1].performTouchInput { click() }
        settle()
        assertEquals(emptyList<Any>(), core.answers)
        pause(400)
        rule.onAllNodesWithText("Allow")[1].performTouchInput { click() }
        settle()
        assertEquals(listOf("later" to Answer.Allow), core.answers)
    }

    @Test
    fun `a request opens whole and offers what lasts only behind more choices`() {
        tell {
            sessions(add(0, session("a", "Release")))
            tell(ask(request("r", "a")))
        }
        pause(1_000)
        rule.onNodeWithText("Run a command").performTouchInput { click() }
        settle()
        rule.onNodeWithText("Approval: Run a command").assertIsDisplayed()
        assertEquals(false, shows("Allow for this conversation"))
        rule.onNodeWithText("More choices").performClick()
        settle()
        rule.onNodeWithText("Allow for this conversation").performClick()
        settle()
        assertEquals(listOf("r" to Answer.AllowAlways), core.answers)

    @Test
    fun `what is asked about stands under the name of who gets it, and of the tool that nobody knows`() {
        tell { sessions(add(0, session("a", "Release"))) }
        for ((tool, phone, above) in listOf(Triple("send_to_phone", "Pixel 9", "Pixel 9"), Triple("mcp__notes__add", null, "notes \u203a add"))) {
            val kind = RequestKind.Tool(tool, "/w/.env", null, null, phone)
            tell { tell(ask(Request(tool, "a", kind, null, null, 1, null))) }
            rule.runOnUiThread { app.going.value = Place.Asked(RequestRef("pc", tool)) }
            settle()
            val (name, target) = listOf(above, "/w/.env").map { rule.onNodeWithText(it).fetchSemanticsNode().boundsInWindow }
            assertTrue("$name lies above $target", name.bottom <= target.top)
        }
    }

    @Test
    fun `questions are answered together, one in the person's own words`() {
        val options = listOf(CoreChoice("Red", null), CoreChoice("Blue", null))
        val kind =
            RequestKind.Questions(
                listOf(
                    Question("Which colour?", null, options, several = false, recommended = null),
                    Question("What name?", null, emptyList(), several = false, recommended = null),
                    Question("Which sizes?", null, listOf(CoreChoice("S", null), CoreChoice("L", null)), several = true, recommended = null),
                ),
            )
        tell {
            sessions(add(0, session("a", "Release")))
            tell(ask(Request("q", "a", kind, null, null, 0, null)))
        }
        pause(1_000)
        rule.onNodeWithText("Answer").performTouchInput { click() }
        settle()
        rule.onNodeWithText("Red").performClick()
        rule.onNodeWithText("Blue").performClick()
        rule.onAllNodes(hasSetTextAction())[1].performTextInput("Coy")
        settle()
        rule.onNodeWithText("The agent decides the question you leave open.").assertIsDisplayed()
        pause(1_000)
        rule.onNodeWithText("Send answers").performTouchInput { click() }
        settle()
        val given = (core.answers.single().second as Answer.Answers).answers
        assertEquals(listOf("Blue"), given[0]?.picked)
        assertEquals("Coy", given[1]?.text)
        assertEquals("what was left out is for the agent to decide", null, given[2])
    }

    @Test
    fun `a message is typed, kept, sent once, and shown before the computer has it`() {
        tell { sessions(add(0, session("a", "Release"))) }
        rule.onNodeWithText("Release").performClick()
        settle()
        tell { rows("a", rowsAt(0, 0, person("1", "First"), reply("2", "Hello there")), state = state()) }
        until("the answer") { shows("Hello there") }
        rule.onNode(hasSetTextAction()).performTextInput("Go on 계속")
        settle()
        rule.activityRule.scenario.moveToState(androidx.lifecycle.Lifecycle.State.CREATED)
        val onDisk = Drafts(app.filesDir.resolve("drafts"), CoroutineScope(Dispatchers.Unconfined))
        assertEquals("Go on 계속", onDisk.message(SessionRef("pc", "a")).text.toString())
        rule.activityRule.scenario.moveToState(androidx.lifecycle.Lifecycle.State.RESUMED)
        settle()
        core.onSend = { _, _ -> FakeCore.forever() }
        rule.onNodeWithContentDescription("Send").performClick()
        until("the message") { core.asked.contains("send a Go on 계속") }
        settle()
        rule.onNodeWithText("Go on 계속").assertIsDisplayed()
        rule.onNodeWithText("Sending").assertIsDisplayed()
        tell { rows("a", rowsAt(2, 0, person("3", "Go on 계속", names.last()))) }
        until("its own row") { !shows("Sending") }
        assertEquals("it is shown once", 1, rule.onAllNodesWithText("Go on 계속").fetchSemanticsNodes().size)
    }

    @Test
    fun `new text comes in at the end, unless the person reads further up`() {
        tell { sessions(add(0, session("a", "Release", working = true))) }
        rule.onNodeWithText("Release").performClick()
        settle()
        val long = List(40) { "Paragraph $it of a long answer." }
        fun text(count: Int, more: String = "") = reply("r", (long.take(count) + more).joinToString("\n\n"))
        tell { rows("a", rowsAt(0, 0, person("1", "Write"), text(20)), state = state(working = true)) }
        until("the end") { shows("Paragraph 19") }
        rule.onNodeWithText("Paragraph 19 of a long answer.").assertIsDisplayed()
        tell { rows("a", row(1, text(30))) }
        until("the new end") { shows("Paragraph 29") }
        rule.onNodeWithText("Paragraph 29 of a long answer.").assertIsDisplayed()

        rule.onNode(SemanticsMatcher.keyIsDefined(androidx.compose.ui.semantics.SemanticsActions.ScrollToIndex)).performTouchInput { swipeDown() }
        settle()
        rule.onNodeWithText("Jump to the end").assertIsDisplayed()
        fun places() = rule
            .onAllNodes(hasText("Paragraph", substring = true))
            .fetchSemanticsNodes()
            .associate { it.config.getOrNull(SemanticsProperties.Text).toString() to it.positionInRoot.y }
        val before = places()
        tell { rows("a", row(1, text(40, "Last words"))) }
        rule.waitForIdle()
        assertEquals("nothing moves under the eyes of whoever reads", before, places())
        rule.onNodeWithText("Jump to the end").performClick()
        until("the last words") { shows("Last words") }
        rule.onNodeWithText("Last words").assertIsDisplayed()
        tell { rows("a", row(1, text(40, "Last words of all"))) }
        until("more of them") { shows("Last words of all") }
        rule.onNodeWithText("Last words of all").assertIsDisplayed()
    }

    @Test
    fun `a task starts and its screen goes on as its conversation`() {
        tell { sessions() }
        rule.onNodeWithContentDescription("New task").performClick()
        settle()
        rule.onNode(hasSetTextAction()).performTextInput("Build it")
        settle()
        core.onStart = { _, _ -> FakeCore.forever() }
        rule.onNodeWithText("Start").performClick()
        until("the task") { core.asked.contains("start null Build it") }
        settle()
        assertTrue(shows("Starting"))
        assertEquals("the field is empty for the next one", "", app.drafts.task().text.toString())
    }

    @Test
    fun `an answer from elsewhere is told to whoever looks at the request`() {
        tell {
            sessions(add(0, session("a", "Release")))
            tell(ask(request("r", "a")))
        }
        pause(1_000)
        rule.onNodeWithText("Run a command").performTouchInput { click() }
        settle()
        tell { tell(ask()) }
        rule.onNodeWithText("This request is already settled").assertIsDisplayed()
        assertEquals(0, rule.onAllNodesWithText("Allow just once").fetchSemanticsNodes().size)
    }

    @Test
    fun `an answered card goes to where its session is`() {
        tell {
            sessions(add(0, session("a", "Release", asks = true)))
            tell(ask(request("r", "a")))
        }
        pause(1_000)
        rule.onNodeWithText("Allow").performTouchInput { click() }
        settle()
        tell {
            tell(ask())
            sessions(SessionEdit.Replace(0u, session("a", "Release", working = true)))
        }
        assertEquals(false, shows("Waiting for you"))
        rule.onNodeWithText("Release").assertIsDisplayed()
        rule.onNodeWithText("Working").assertIsDisplayed()
    }
}
