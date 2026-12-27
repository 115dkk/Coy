package dev.dkk115.coy.ui

import android.os.Looper
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isToggleable
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.test.core.app.ApplicationProvider
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.add
import dev.dkk115.coy.core.FakeCore.Companion.reply
import dev.dkk115.coy.core.FakeCore.Companion.rowsAt
import dev.dkk115.coy.core.FakeCore.Companion.session
import dev.dkk115.coy.core.FakeCore.Companion.state
import dev.dkk115.coy.core.Model
import dev.dkk115.coy.core.ModelChoice
import dev.dkk115.coy.core.PhoneFailure
import dev.dkk115.coy.core.Provider
import dev.dkk115.coy.core.StartContext
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** The model of a new task and of a conversation, as a person chooses it in the app, over a core that a test plays. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h640dp-xhdpi")
class ChosenModelTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private val core = FakeCore()
    private val app get() = ApplicationProvider.getApplicationContext<CoyApp>()
    private val openai = Provider("openai", "ChatGPT", listOf(Model("astra", "Astra", listOf("high", "max"), "high"), Model("mini", "Mini", emptyList(), null)))
    private val anthropic =
        Provider("anthropic", "Claude", listOf(Model("opus", "Opus", listOf("low", "high"), "high"), Model("haiku", "Haiku", emptyList(), null)))

    @Before
    fun connect() {
        core.onModels = { listOf(openai, anthropic) }
        core.onUsual = { ModelChoice("anthropic", "opus", "high") }
        core.onStart = { _, _ -> FakeCore.forever() }
        core.onStarting = { _, model, ultracode ->
            StartContext(
                if (ultracode == true) {
                    "9k"
                } else if (model == null) {
                    "7k"
                } else {
                    "5k"
                },
                "200k",
                4u,
                false,
                emptyList(),
                emptyList(),
            )
        }
        rule.runOnUiThread { app.cores.add("pc", "Office", way = core.way) }
        rule.waitForIdle()
        core.online()
        core.sessions(add(0, session("a", "Release")))
        settle()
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

    private fun shows(text: String) = rule.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty()

    private fun offers(says: String) = rule.onAllNodesWithContentDescription(says).fetchSemanticsNodes().isNotEmpty()

    /** On the sheet, which lies over a chip that can say the same. */
    private fun press(text: String) {
        until(text) { shows(text) }
        rule.onAllNodesWithText(text).onLast().performClick()
        settle()
    }

    /** Opens the sheet by the chip, which says [holds]. */
    private fun choose(holds: String) {
        until(holds) { offers("Model to use, $holds") }
        rule.onNodeWithContentDescription("Model to use, $holds").performClick()
        settle()
    }

    private fun write(text: String) {
        rule.onNodeWithContentDescription("New task").performClick()
        rule.runOnUiThread { rule.activity.keyboard(520) }
        rule.onNodeWithContentDescription("New task").performTextInput(text)
        settle()
    }

    private fun start() {
        rule.onNodeWithContentDescription("Start").performClick()
        until("the task") { core.startedOn.isNotEmpty() }
    }

    /** Before the task has a session: what comes of it is of no matter here. */
    private fun home() {
        settle()
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        settle()
        until("the list") { offers("New task") }
    }

    @Test
    fun `a task begins on the computer's model until the person chooses one, and the next one on that`() {
        write("One")
        until("the model") { offers("Model to use, Opus, High") }
        start()
        assertEquals("it is left to the computer", listOf<ModelChoice?>(null), core.startedOn)
        home()
        write("Two")
        choose("Opus, High")
        assertTrue("it opens at the provider in use", shows("Claude") && shows("Haiku") && !shows("ChatGPT"))
        rule.onNodeWithContentDescription("Back").performClick()
        settle()
        press("ChatGPT")
        press("Astra")
        press("Max")
        until("the chip") { offers("Model to use, Astra, Max") }
        core.startedOn.clear()
        start()
        val astra = ModelChoice("openai", "astra", "max")
        assertEquals(listOf<ModelChoice?>(astra), core.startedOn)
        home()
        write("Three")
        choose("Astra, Max")
        rule.onNodeWithContentDescription("Back").performClick()
        press("Default model")
        until("the computer's own") { offers("Model to use, Opus, High") }
        core.startedOn.clear()
        start()
        assertEquals(listOf<ModelChoice?>(null), core.startedOn)
    }

    @Test
    fun `what a task would begin with is reckoned for the model that is chosen`() {
        write("One")
        until("the first size") { offers("Expected starting context, 7k") }
        choose("Opus, High")
        press("Haiku")
        until("the other size") { offers("Expected starting context, 5k") }
    }

    @Test
    fun `ultracode is offered where the computer has it, holds for one task, and counts for what that begins with`() {
        core.onUsualUltracode = { false }
        write("One")
        until("the first size") { offers("Expected starting context, 7k") }
        choose("Opus, High")
        press("Ultracode")
        until("the switch") { rule.onAllNodes(hasText("Ultracode") and isToggleable()).fetchSemanticsNodes().size == 1 }
        rule.onNode(hasText("Ultracode") and isToggleable()).assertIsOn()
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        until("the other size") { offers("Expected starting context, 9k") }
        assertTrue("it is said beside the model", offers("Model to use, Ultracode"))
        start()
        assertEquals(listOf<Boolean?>(true), core.startedWith)
        home()
        core.startedWith.clear()
        core.startedOn.clear()
        write("Two")
        until("the model") { offers("Model to use, Opus, High") }
        assertTrue(!offers("Model to use, Ultracode"))
        start()
        assertEquals("the next one is left to the computer again", listOf<Boolean?>(null), core.startedWith)
    }

    @Test
    fun `a computer that does not tell of ultracode has no switch for it`() {
        write("One")
        choose("Opus, High")
        assertTrue(!shows("Ultracode"))
    }

    @Test
    fun `a chosen model that the computer has no more is not started on`() {
        rule.runOnUiThread { app.models.choose("pc", dev.dkk115.coy.model.ModelChoice("gone", "gone")) }
        write("One")
        until("the computer's own") { offers("Model to use, Opus, High") }
        start()
        assertEquals(listOf<ModelChoice?>(null), core.startedOn)
    }

    @Test
    fun `a conversation goes on in the model that is picked, and one that is not taken is said`() {
        rule.onNodeWithText("Release").performClick()
        settle()
        val opus = ModelChoice("anthropic", "opus", "high")
        core.rows("a", rowsAt(0, 0, reply("1", "Hello there")), state = state(model = opus))
        until("the answer") { shows("Hello there") }
        rule.onNodeWithContentDescription("Message").performClick()
        rule.runOnUiThread { rule.activity.keyboard(520) }
        settle()
        choose("Opus, High")
        core.onSetModel = { throw PhoneFailure.Refused("unavailable", "no") }
        press("Opus")
        rule.onAllNodesWithText("High").onLast().assertIsSelected()
        press("Low")
        assertEquals(1, core.asked.count { it == "model a anthropic opus low" })
        until("why") { shows("The model couldn’t be changed. Try again.") }
        core.onSetModel = {}
        press("Low")
        assertEquals(2, core.asked.count { it == "model a anthropic opus low" })
        until("the end of the sheet") { !shows("Low") }
        core.rows("a", state = state(model = opus.copy(effort = "low")))
        until("the chip") { offers("Model to use, Opus, Low") }
        core.away()
        settle()
        assertTrue("a computer that is away takes no other one", !offers("Model to use, Opus, Low"))
    }

    @Test
    fun `ultracode is switched in a conversation, and stands as the computer has it once that says no`() {
        rule.onNodeWithText("Release").performClick()
        settle()
        val opus = ModelChoice("anthropic", "opus", "high")
        core.rows("a", rowsAt(0, 0, reply("1", "Hello there")), state = state(model = opus, ultracode = false))
        until("the answer") { shows("Hello there") }
        rule.onNodeWithContentDescription("Message").performClick()
        rule.runOnUiThread { rule.activity.keyboard(520) }
        settle()
        choose("Opus, High")
        val switch = rule.onNode(hasText("Ultracode") and isToggleable())
        core.onUltracode = { throw PhoneFailure.Refused("unavailable", "no") }
        switch.performClick()
        settle()
        assertEquals(1, core.asked.count { it == "ultracode a true" })
        switch.assertIsOff()
        core.onUltracode = {}
        switch.performClick()
        settle()
        switch.assertIsOn()
        core.rows("a", state = state(model = opus, ultracode = true))
        settle()
        switch.assertIsOn()
        assertTrue(offers("Model to use, Ultracode"))
    }
}
