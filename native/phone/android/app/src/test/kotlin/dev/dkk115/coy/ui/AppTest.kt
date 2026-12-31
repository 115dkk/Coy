package dev.dkk115.coy.ui

import android.os.Looper
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.click
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeDown
import androidx.test.core.app.ApplicationProvider
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.core.AmountKind
import dev.dkk115.coy.core.Answer
import dev.dkk115.coy.core.ContextSize
import dev.dkk115.coy.core.ContextUse
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.add
import dev.dkk115.coy.core.FakeCore.Companion.far
import dev.dkk115.coy.core.FakeCore.Companion.person
import dev.dkk115.coy.core.FakeCore.Companion.reply
import dev.dkk115.coy.core.FakeCore.Companion.request
import dev.dkk115.coy.core.FakeCore.Companion.row
import dev.dkk115.coy.core.FakeCore.Companion.rowsAt
import dev.dkk115.coy.core.FakeCore.Companion.session
import dev.dkk115.coy.core.FakeCore.Companion.state
import dev.dkk115.coy.core.FakeCore.Companion.stepItem
import dev.dkk115.coy.core.FakeCore.Companion.steps
import dev.dkk115.coy.core.FakeCore.Companion.stopped
import dev.dkk115.coy.core.FakeCore.Companion.ways
import dev.dkk115.coy.core.Model
import dev.dkk115.coy.core.NoWay
import dev.dkk115.coy.core.PhoneFailure
import dev.dkk115.coy.core.PhoneUpdate
import dev.dkk115.coy.core.Plan
import dev.dkk115.coy.core.PlanAmount
import dev.dkk115.coy.core.PlanLimit
import dev.dkk115.coy.core.Provider
import dev.dkk115.coy.core.Question
import dev.dkk115.coy.core.Request
import dev.dkk115.coy.core.RequestKind
import dev.dkk115.coy.core.RowItem
import dev.dkk115.coy.core.SessionEdit
import dev.dkk115.coy.core.StepState
import dev.dkk115.coy.core.WayOn
import dev.dkk115.coy.model.Decision
import dev.dkk115.coy.model.Fate
import dev.dkk115.coy.model.RequestRef
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.store.Drafts
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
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
import java.time.Duration
import dev.dkk115.coy.core.Asks as CommandAsks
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
        assertEquals(false, shows("Allow all commands in this conversation"))
        rule.onNodeWithText("More choices").performClick()
        settle()
        rule.onNodeWithText("Allow all commands in this conversation").performClick()
        settle()
        assertEquals(listOf("r" to Answer.AllowAlways), core.answers)
    }

    @Test
    fun `a command's yes or no is answered on its card, with the word that it wants`() {
        tell {
            sessions(add(0, session("a", "Release")))
            tell(ask(FakeCore.command("t:1", "a", CommandAsks.YES_NO, "Do you want to continue? [Y/n]", listOf("  ripgrep"))))
        }
        pause(1_000)
        core.onAnswer = { FakeCore.forever() }
        rule.onNodeWithText("Do you want to continue? [Y/n]").assertIsDisplayed()
        rule.onNodeWithText("Yes").performTouchInput { click() }
        settle()
        assertEquals(listOf("command:t:1" to Answer.Type("Y")), core.answers)
        rule.onNodeWithText("Answered").assertIsDisplayed()
    }

    @Test
    fun `a password for a command is typed on its page, and stays nowhere`() {
        tell {
            sessions(add(0, session("a", "Release")))
            tell(ask(FakeCore.command("t:1", "a", CommandAsks.PASSWORD, "[sudo] password for me:")))
        }
        core.onAnswer = { throw PhoneFailure.Protocol("?") }
        rule.runOnUiThread { app.going.value = Place.Asked(RequestRef("pc", "command:t:1")) }
        settle()
        rule.onNodeWithText("Enter").assertIsNotEnabled()
        rule.onNodeWithContentDescription("Password").performTextInput("hunter2")
        settle()
        // What stands there for others to read is dots, and a screen reader is told so.
        rule.onNodeWithContentDescription("Password").assert(SemanticsMatcher.keyIsDefined(SemanticsProperties.Password))
        rule.onNodeWithText("Enter").performClick()
        settle()
        assertEquals(listOf("command:t:1" to Answer.TypeSecret("hunter2")), core.answers)
        // It did not arrive: the person types it once more.
        rule.onNodeWithText("Your answer was not delivered. Try again.").assertIsDisplayed()
        rule.onNodeWithText("Enter").assertIsNotEnabled()
        core.onAnswer = { FakeCore.forever() }
        rule.onNodeWithContentDescription("Password").performTextInput("hunter3")
        rule.onNodeWithText("Enter").performClick()
        settle()
        assertEquals(Fate.Going(Decision.Typed("", secret = true)), app.cores.fates.value[RequestRef("pc", "command:t:1")])
        assertFalse(Decision.Typed("hunter3", secret = true).toString().contains("hunter3"))
    }

    @Test
    fun `a command that cannot be answered is run again or ended`() {
        val deaf = FakeCore.command("t:1", "a", CommandAsks.TEXT, "Name:")
        val kind = (deaf.kind as RequestKind.Command).copy(takesAnswer = false, canRunAgain = true)
        tell {
            sessions(add(0, session("a", "Release")))
            tell(ask(deaf.copy(kind = kind), deaf.copy(id = "command:t:2", kind = kind.copy(canRunAgain = false))))
        }
        for ((id, word, answer) in listOf(Triple("command:t:1", "Run again", Answer.RunAgain), Triple("command:t:2", "Stop command", Answer.Stop))) {
            rule.runOnUiThread { app.going.value = Place.Asked(RequestRef("pc", id)) }
            settle()
            pause(400)
            rule.onNodeWithText(word).performClick()
            settle()
            assertEquals(id to answer, core.answers.last())
        }
        assertEquals("nothing runs again that cannot ask then either", 0, rule.onAllNodesWithText("Run again").fetchSemanticsNodes().size)
    }

    @Test
    fun `a command is allowed from now on by the rules that the computer proposes`() {
        core.onRules = { listOf("cargo test", "git status") }
        tell {
            sessions(add(0, session("a", "Release")))
            tell(ask(Request("r", "a", RequestKind.Tool("bash", "cargo test -p coy && git status -s", null, null, null), null, "/w", 1, null)))
        }
        rule.runOnUiThread { app.going.value = Place.Asked(RequestRef("pc", "r")) }
        settle()
        pause(400)
        rule.onNodeWithText("More choices").performClick()
        settle()
        rule.onNodeWithText("Always allow: cargo test, git status").performClick()
        settle()
        assertEquals(listOf("r" to Answer.AllowBy(listOf("cargo test", "git status"))), core.answers)
        rule.onNodeWithText("Allowed").assertIsDisplayed()
    }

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
    fun `how far a task is stands in the list and over the field`() {
        tell { sessions(add(0, session("a", "Release", working = true, far = far(3, 8)), session("b", "Fonts", working = true))) }
        assertTrue("heard as words", shows("Steps done: 3 of 8"))
        assertEquals("one that says nothing has nothing", 1, rule.onAllNodesWithText("Steps done", substring = true).fetchSemanticsNodes().size)
        rule.onNodeWithText("Release").performClick()
        settle()
        val all = listOf(stepItem("Read", StepState.DONE), stepItem("Move", StepState.DROPPED), stepItem("Write", StepState.IN_HAND), stepItem("Publish"))
        tell { rows("a", rowsAt(0, 0, reply("1", "Hello there")), state = state(working = true, steps = steps("One" to all.take(3), "Two" to all.drop(3)))) }
        until("the line") { shows("Steps done: 1 of 3, Write") }
        rule.onNodeWithText("Steps done: 1 of 3, Write").performClick()
        settle()
        for (words in listOf("One", "Two", "Publish", "Move", "Dropped step", "Steps done: 1")) {
            rule.onNodeWithText(words, useUnmergedTree = true).assertExists()
        }
        tell { rows("a", state = state()) }
        until("the end of the list") { !shows("Publish") && !shows("Steps done: 1") }
    }

    private val plan =
        Plan(
            listOf(PlanLimit(5 * 3_600_000, "", emptyList(), 62u, false, null), PlanLimit(168 * 3_600_000, "", listOf("Fable"), 7u, true, null)),
            listOf(PlanAmount(AmountKind.CREDITS, "\$12.50")),
            System.currentTimeMillis(),
        )

    private fun use(chosen: String = "500k") = ContextUse(
        "310k",
        "500k",
        62u,
        false,
        listOf(200_000L to "200k", 500_000L to "500k", 1_000_000L to "1M").map { (tokens, said) ->
            ContextSize(tokens, said, byDefault = said == "500k", chosen = said == chosen, tight = said == "200k")
        },
        "1M".takeIf { chosen == "1M" },
        byPlan = true,
        compacts = true,
    )

    /** Opens a conversation that uses this. */
    private fun uses(use: ContextUse?, plan: Plan?, working: Boolean = false) {
        tell { sessions(add(0, session("a", "Release"))) }
        rule.onNodeWithText("Release").performClick()
        settle()
        tell { rows("a", rowsAt(0, 0, reply("1", "Hello there")), state = state(working, use = use, plan = plan)) }
        until("the answer") { shows("Hello there") }
    }

    private fun asked(what: String) = core.asked.count { it == what }

    @Test
    fun `a typed command reaches the computer as what it is, and a mistyped one not at all`() {
        uses(use(), plan)
        for (typed in listOf("/compact", "/compcat")) {
            rule.onNode(hasSetTextAction()).performTextInput(typed)
            settle()
            rule.onNodeWithContentDescription("Send").performClick()
            settle()
        }
        until("the command") { asked("compact a") == 1 }
        assertTrue(shows("Unknown command: /compcat"))
        assertEquals("neither is a message", emptyList<String>(), core.asked.filter { it.startsWith("send") })
    }

    @Test
    fun `a limit that is nearly used up is seen at the ring, and the sheet says what is left`() {
        uses(use(), plan)
        assertEquals("nobody has looked", 0, asked("plan a") + asked("sizes a"))
        rule.onNodeWithContentDescription("Context 62% used. Nearly used up: 7d Fable (7% left)").performClick()
        settle()
        assertEquals(listOf(1, 1), listOf("plan a", "sizes a").map(::asked))
        for (words in listOf("310k / 500k", "62% left", "\$12.50 left")) rule.onNodeWithText(words, useUnmergedTree = true).assertIsDisplayed()
        core.onPlan = { throw PhoneFailure.Refused(null, "busy") }
        rule.onNodeWithContentDescription("Refresh usage").performClick()
        settle()
        assertEquals("the provider is asked when the person wants it", 1, asked("plan a anew"))
        rule.onNodeWithText("Couldn't load usage.").assertExists()
    }

    @Test
    fun `where nothing is known of a plan the sheet has the context alone, and without that there is no ring`() {
        uses(use(), null)
        rule.onNodeWithContentDescription("Context 62% used").performClick()
        settle()
        rule.onNodeWithText("310k / 500k", useUnmergedTree = true).assertIsDisplayed()
        assertTrue(!shows("Usage limits") && !shows("Credits"))
        tell { rows("a", state = state()) }
        until("nothing to tell") { rule.onAllNodesWithContentDescription("Context", substring = true).fetchSemanticsNodes().isEmpty() }
    }

    @Test
    fun `a size without room for the conversation is chosen only after the warning`() {
        uses(use(), plan)
        rule.onNodeWithContentDescription("Context 62% used", substring = true).performClick()
        settle()
        val open = {
            rule.onNodeWithText("310k / 500k").performClick()
            settle()
        }
        open()
        rule.onNodeWithText("200k").performClick()
        settle()
        assertTrue("it is said what that costs", shows("and is compacted with your next message."))
        assertTrue(core.asked.none { it.startsWith("size a") })
        rule.onNodeWithText("Cancel").performClick()
        settle()
        assertTrue(!shows("is compacted with your next message") && shows("It counts from your next message."))
        rule.onNodeWithText("200k").performClick()
        settle()
        pause(1_000)
        rule.onNodeWithText("Use 200k").performScrollTo().performClick()
        settle()
        assertEquals(1, asked("size a 200000"))
        open()
        core.onSize = { throw PhoneFailure.Refused(null, "no") }
        rule.onNodeWithText("1M").performClick()
        settle()
        assertEquals("one with room is taken at once", 1, asked("size a 1000000"))
        assertTrue(shows("The size couldn’t be changed."))
        tell { rows("a", state = state(use = use(chosen = "1M"), plan = plan)) }
        until("the next size") { shows("From your next message on: 1M") }
    }

    @Test
    fun `what is left is asked for when a turn ends, and not when a conversation is opened`() {
        uses(use(), plan, working = true)
        assertEquals(0, asked("plan a"))
        tell { rows("a", state = state(working = false, use = use(), plan = plan)) }
        until("the question") { asked("plan a") == 1 }
        tell { rows("a", rowsAt(1, 0, reply("2", "And more")), state = state(working = false, use = use(), plan = plan)) }
        settle()
        assertEquals(1, asked("plan a"))
    }

    /** Five hours from now, whatever the time is. */
    private val reset get() = System.currentTimeMillis() + 5 * 3_600_000

    /** Opens a conversation that ends with this, and offers these. */
    private fun stopped(end: RowItem, vararg ways: WayOn) {
        tell { sessions(add(0, session("a", "Release"))) }
        rule.onNodeWithText("Release").performClick()
        settle()
        tell { rows("a", rowsAt(0, 0, reply("1", "Hello there"), end), state = state(ways = ways(end.id, *ways))) }
        until("the answer") { shows("Hello there") }
        pause(1_000)
    }

    /** [lies]: it lies still, and not among the cells of the conversation. */
    private fun press(words: String, lies: Boolean = false) {
        rule.onNodeWithText(words, substring = true).run { if (lies) this else performScrollTo() }.performClick()
        settle()
    }

    private fun button(words: String) = SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button) and hasText(words, substring = true)

    @Test
    fun `a limit offers to wait for it, once, and what comes of it stands over the field`() {
        val at = reset
        val answer = CompletableDeferred<NoWay?>()
        core.onWay = { answer.await() }
        stopped(stopped("e", at), WayOn.OtherModel, WayOn.WhenReset(at))
        assertEquals("the models are looked at when somebody needs one", 1, asked("ways a"))
        assertTrue(shows("You reached the Claude usage limit."))
        assertTrue("the button has the time", !shows("Resets at"))
        press("Continue when the limit resets")
        rule.onNode(button("Continue when the limit resets")).assertIsNotEnabled()
        rule.onNode(button("Continue in another model")).assertIsNotEnabled()
        answer.complete(null)
        settle()
        assertEquals(1, asked("go on a later"))
        tell { rows("a", state = state(ways = ways("e", WayOn.OtherModel), goesOnAt = at)) }
        until("the plan") { shows("Continues ") }
        rule.onNode(button("Continue in another model")).assertIsEnabled()
        assertTrue("the line has the time", !shows("Resets at"))
        core.onStopWaiting = { throw PhoneFailure.Refused(null, "no") }
        press("Cancel", lies = true)
        assertEquals(1, asked("stop waiting a"))
        assertTrue(shows("Could not cancel. Try again."))
        core.onStopWaiting = {}
        press("Cancel", lies = true)
        assertEquals(2, asked("stop waiting a"))
        assertTrue(!shows("Could not cancel."))
        tell { rows("a", state = state(ways = ways("e", WayOn.OtherModel, WayOn.WhenReset(at)))) }
        until("no plan") { !shows("Continues ") }
    }

    @Test
    fun `a turn goes on once, and a refusal says why and lets the person try again`() {
        core.onWay = { NoWay.NOTHING_WENT }
        stopped(stopped("e"), WayOn.Again)
        press("Retry")
        assertEquals(1, asked("go on a attempt:e"))
        assertTrue(shows("Unable to resume this turn."))
        core.onWay = { throw PhoneFailure.Lost() }
        press("Retry")
        assertTrue("that the computer is away stands at the top", !shows("Unable to resume"))
        core.onWay = { null }
        press("Retry")
        press("Retry")
        assertEquals("the computer takes it once", 3, asked("go on a attempt:e"))
        tell { rows("a", state = state(working = true)) }
        until("the turn") { !shows("Retry") }
        // It has ended the same way.
        tell { rows("a", state = state(ways = ways("e", WayOn.Again))) }
        until("the end") { shows("Retry") }
        pause(1_000)
        press("Retry")
        assertEquals(4, asked("go on a attempt:e"))
    }

    @Test
    fun `a model that is picked goes on with the turn, and what cannot be is said`() {
        core.onModels = { throw PhoneFailure.Lost() }
        stopped(stopped("e", reset), WayOn.OtherModel)
        assertTrue("nothing else says when", shows("Resets at"))
        press("Continue in another model")
        assertTrue(shows("Couldn't load models"))
        val models = listOf("one" to "Astra", "two" to "Fable").map { (id, name) -> Model(id, name, emptyList(), null) }
        core.onModels = { listOf(Provider("openai", "ChatGPT", models)) }
        press("Try again", lies = true)
        assertTrue(shows("ChatGPT") && shows("Astra"))
        core.onWay = { NoWay.MODEL }
        press("Fable", lies = true)
        assertEquals(1, asked("go on a attempt:e in openai two"))
        until("the sheet has gone") { !shows("Astra") }
        assertTrue(shows("The conversation cannot continue in this model."))
        assertEquals(2, asked("models a"))
    }

    @Test
    fun `a computer that is away is asked for nothing, and what it was to do by now nobody knows`() {
        val at = reset
        stopped(stopped("e", at), WayOn.OtherModel, WayOn.WhenReset(at))
        tell { rows("a", state = state(ways = ways("e", WayOn.OtherModel), goesOnAt = at)) }
        until("the plan") { shows("Continues ") }
        tell { away() }
        rule.onNode(button("Continue in another model")).assertIsNotEnabled()
        rule.onNode(button("Cancel")).assertIsNotEnabled()
        tell { online() }
        tell { rows("a", state = state(ways = ways("e", WayOn.OtherModel), goesOnAt = 1_000)) }
        until("a time that has passed") { shows("Continues ") }
        tell { away() }
        assertTrue(!shows("Continues "))
    }

    @Test
    fun `one that waits stands in the list with its time`() {
        tell { sessions(add(0, session("a", "Release", goesOnAt = reset), session("b", "Notes"))) }
        assertEquals(1, rule.onAllNodesWithText("Continues ", substring = true).fetchSemanticsNodes().size)
        tell { away() }
        assertTrue("it is not past", shows("Continues "))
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
        rule.onNodeWithContentDescription("Start").assertIsNotEnabled()
        rule.onNodeWithContentDescription("New task").performTextInput("Build it")
        settle()
        core.onStart = { _, _ -> FakeCore.forever() }
        rule.onNodeWithContentDescription("Start").performClick()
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
