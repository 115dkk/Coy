package dev.dkk115.coy.ui

import android.os.Looper
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.test.core.app.ApplicationProvider
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.core.Damage
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.add
import dev.dkk115.coy.core.FakeCore.Companion.person
import dev.dkk115.coy.core.FakeCore.Companion.reply
import dev.dkk115.coy.core.FakeCore.Companion.rowsAt
import dev.dkk115.coy.core.FakeCore.Companion.session
import dev.dkk115.coy.core.FakeCore.Companion.state
import dev.dkk115.coy.core.PhoneFailure
import dev.dkk115.coy.core.RowContent
import dev.dkk115.coy.core.RowItem
import kotlinx.coroutines.CompletableDeferred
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

/** Emptying the context of a conversation, and one whose record is damaged, over a core that a test plays. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h640dp-xhdpi")
class ClearTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private val core = FakeCore()
    private val app get() = ApplicationProvider.getApplicationContext<CoyApp>()
    private val said = arrayOf(person("u", "Write the notes"), reply("1", "It is done"))

    @Before
    fun connect() {
        rule.runOnUiThread { app.cores.add("pc", "Office", way = core.way) }
        rule.waitForIdle()
        core.online()
        core.sessions(add(0, session("a", "Release")))
        settle()
        rule.onNodeWithText("Release").performClick()
        settle()
        core.rows("a", rowsAt(0, 0, *said), state = state())
        until("the answer") { shows("It is done") }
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

    private fun press(text: String) {
        rule.onAllNodesWithText(text).onLast().performClick()
        settle()
    }

    private fun give(command: String) {
        rule.onNode(hasSetTextAction()).performTextReplacement(command)
        rule.onNodeWithContentDescription("Send").performClick()
        settle()
    }

    private fun asked(what: String) = core.asked.count { it == what }

    @Test
    fun `what was said stays, and a line says where the context ends`() {
        give("/clear")
        until("the call") { asked("clear a") == 1 }
        core.rows("a", rowsAt(2, 0, RowItem("c", null, RowContent.Cleared)))
        until("the line") { shows("Context cleared") }
        assertTrue(shows("Write the notes") && shows("It is done"))
        assertFalse("no message", core.asked.any { it.startsWith("send") })
    }

    @Test
    fun `an empty context and a refusal are said until something is typed`() {
        core.onClear = { false }
        give("/clear")
        until("that there is nothing in it") { shows("The context is empty already") }
        rule.onNode(hasSetTextAction()).performTextInput("a")
        settle()
        assertFalse(shows("The context is empty already"))
        core.onClear = { throw PhoneFailure.Refused("CONTEXT_BUSY", "The conversation is at work.") }
        give("/clear")
        until("the refusal") { shows("The context could not be cleared") }
        assertFalse("the core's own words", shows("at work"))
        // It may have been done, and the conversation says so then.
        core.onClear = { throw PhoneFailure.Lost() }
        give("/clear")
        until("the third") { asked("clear a") == 3 }
        settle()
        assertFalse(shows("The context could not be cleared"))
    }

    @Test
    fun `it waits for the end of the turn`() {
        core.rows("a", state = state(working = true))
        until("the turn") { rule.onAllNodesWithText("Working", substring = true).fetchSemanticsNodes().isNotEmpty() }
        give("/clear")
        assertTrue(shows("This command is not available right now."))
        assertEquals(0, asked("clear a"))
    }

    @Test
    fun `a damaged one is repaired after a question, and has its field again`() {
        val ends = CompletableDeferred<Unit>()
        core.onRepair = { ends.await() }
        core.rows("a", state = state().copy(damage = Damage(repairable = true, keptUntil = null)))
        until("the card") { shows("This conversation is damaged") }
        rule.onNode(hasSetTextAction()).assertDoesNotExist()
        press("Repair")
        assertTrue(shows("Everything from the damaged part on is taken out"))
        press("Cancel")
        assertEquals(0, asked("repair a"))
        press("Repair")
        press("Repair")
        until("the call") { asked("repair a") == 1 }
        rule.onNode(hasText("Repair")).assertIsNotEnabled()
        ends.complete(Unit)
        core.rows("a", state = state())
        until("the field") { !shows("This conversation is damaged") }
        rule.onNode(hasSetTextAction()).assertExists()
        // The next one has nothing of the last.
        core.onRepair = { throw PhoneFailure.Refused(null, "no") }
        core.rows("a", state = state().copy(damage = Damage(repairable = true, keptUntil = 1_700_000_000_000)))
        until("the card again") { shows("This conversation is damaged") }
        press("Repair")
        assertTrue(shows("Everything after"))
        press("Repair")
        until("the failure") { shows("Repair failed. Please try again") }
    }

    @Test
    fun `one that cannot be repaired goes on in a copy`() {
        core.rows("a", state = state().copy(damage = Damage(repairable = false, keptUntil = null)))
        until("the card") { shows("This conversation takes no more messages") }
        press("Continue in a new task")
        until("the copy is opened") { asked("open copy") == 1 }
        assertEquals(1, asked("copy a"))
    }
}
