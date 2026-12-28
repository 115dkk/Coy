package dev.dkk115.coy.ui

import android.os.Looper
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.test.core.app.ApplicationProvider
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.add
import dev.dkk115.coy.core.FakeCore.Companion.reply
import dev.dkk115.coy.core.FakeCore.Companion.rowsAt
import dev.dkk115.coy.core.FakeCore.Companion.session
import dev.dkk115.coy.core.FakeCore.Companion.state
import dev.dkk115.coy.core.PhoneFailure
import dev.dkk115.coy.core.Run
import dev.dkk115.coy.core.RunState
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

/** What is over is put away and brought back, and a run of ultracode is ended, over a core that a test plays. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h640dp-xhdpi")
class PutAwayTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private val core = FakeCore()
    private val app get() = ApplicationProvider.getApplicationContext<CoyApp>()

    @Before
    fun connect() {
        rule.runOnUiThread { app.cores.add("pc", "Office", way = core.way) }
        rule.waitForIdle()
        core.online()
        core.sessions(add(0, session("a", "Release"), session("b", "Fonts", working = true)))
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

    private fun shows(text: String) = rule.onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty()

    private fun offers(says: String) = rule.onAllNodesWithContentDescription(says).fetchSemanticsNodes().isNotEmpty()

    /** What the menu at the head of the conversation offers. It is closed again. */
    private fun canArchive(): Boolean {
        rule.onNodeWithContentDescription("Show more").performClick()
        settle()
        return rule.onAllNodesWithText("Archive").fetchSemanticsNodes().isNotEmpty().also {
            rule.onNodeWithText("Rename").performClick()
            settle()
            rule.onNodeWithText("Cancel").performClick()
            settle()
        }
    }

    private fun open(title: String) {
        rule.onNodeWithText(title).performClick()
        settle()
    }

    @Test
    fun `a conversation is archived by a long press and comes back with one`() {
        rule.onNodeWithText("Release").performTouchInput { longClick() }
        settle()
        assertTrue("nothing is archived by the press alone", core.asked.none { it.startsWith("archive") })
        rule.onNodeWithText("Archive").performClick()
        until("the call") { "archive a" in core.asked }
        until("the line") { shows("Archived") }
        rule.onNodeWithText("Undo").performClick()
        until("the way back") { "unarchive a" in core.asked }
        until("the end of the line") { !shows("Archived") }
    }

    @Test
    fun `what still works cannot be archived`() {
        rule.onNodeWithText("Fonts").performTouchInput { longClick() }
        settle()
        assertFalse(shows("Archive"))
        rule.onNodeWithText("Rename").performClick()
        settle()
        rule.onNodeWithText("Cancel").performClick()
        settle()
        open("Fonts")
        core.rows("b", rowsAt(0, 0, reply("1", "Hello there")), state = state(working = true))
        until("the answer") { shows("Hello there") }
        assertFalse(canArchive())
    }

    @Test
    fun `an open conversation is archived and left, and a computer that says no is told of`() {
        core.onArchive = { throw PhoneFailure.Refused("busy", "no") }
        open("Release")
        core.rows("a", rowsAt(0, 0, reply("1", "Hello there")), state = state())
        until("the answer") { shows("Hello there") }
        rule.onNodeWithContentDescription("Show more").performClick()
        settle()
        rule.onNodeWithText("Archive").performClick()
        until("the list") { offers("New task") }
        until("why") { shows("Couldn’t be archived") }
        assertFalse("there is nothing to undo", shows("Undo"))
    }

    @Test
    fun `what could not be brought back can be tried again`() {
        core.onUnarchive = { throw PhoneFailure.Refused("busy", "no") }
        rule.runOnUiThread { app.putAway.archive(dev.dkk115.coy.model.SessionRef("pc", "a"), "Release") }
        until("the line") { shows("Archived") }
        rule.onNodeWithText("Undo").performClick()
        until("why") { shows("Couldn’t be brought back") }
        core.onUnarchive = {}
        rule.onNodeWithText("Undo").performClick()
        until("the end of the line") { !shows("brought back") }
        assertEquals(2, core.asked.count { it == "unarchive a" })
    }

    @Test
    fun `a run of ultracode goes on in view, and is ended after a question`() {
        val run = Run("r1", "Check the notes", RunState.RUNNING, "Read", 3u, 1u, 12u, System.currentTimeMillis() - 65_000)
        val over = run.copy(id = "r0", name = "The one before", state = RunState.DONE)
        core.onStopRun = { throw PhoneFailure.Refused("busy", "no") }
        open("Release")
        core.rows("a", rowsAt(0, 0, reply("1", "Hello there")), state = state(runs = listOf(over, run)))
        until("the run") { offers("Stop “Check the notes”") }
        assertFalse(shows("The one before"))
        assertFalse("something goes on in it", canArchive())
        rule.onNodeWithContentDescription("Stop “Check the notes”").performClick()
        settle()
        assertTrue(core.asked.none { it.startsWith("stop run") })
        rule.onAllNodesWithText("Stop").onLast().performClick()
        until("why") { shows("Couldn’t be stopped") }
        core.onStopRun = {}
        rule.onNodeWithContentDescription("Stop “Check the notes”").performClick()
        settle()
        rule.onAllNodesWithText("Stop").onLast().performClick()
        until("the wait") { shows("Stopping…") }
        assertEquals(2, core.asked.count { it == "stop run a r1" })
        core.rows("a", state = state())
        until("the end") { !shows("Stopping…") }
        assertTrue(canArchive())
    }
}
