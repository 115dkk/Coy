package dev.dkk115.coy.ui

import android.os.Looper
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.test.core.app.ApplicationProvider
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.core.Became
import dev.dkk115.coy.core.Change
import dev.dkk115.coy.core.ChangeLine
import dev.dkk115.coy.core.ChangedFile
import dev.dkk115.coy.core.Ending
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.add
import dev.dkk115.coy.core.FakeCore.Companion.reply
import dev.dkk115.coy.core.FakeCore.Companion.rowsAt
import dev.dkk115.coy.core.FakeCore.Companion.session
import dev.dkk115.coy.core.FakeCore.Companion.state
import dev.dkk115.coy.core.Hunk
import dev.dkk115.coy.core.LineKind
import dev.dkk115.coy.core.PhoneFailure
import dev.dkk115.coy.core.ProjectChanges
import dev.dkk115.coy.core.RowContent
import dev.dkk115.coy.core.RowItem
import dev.dkk115.coy.core.Say
import dev.dkk115.coy.core.TurnChanges
import dev.dkk115.coy.core.UndoTold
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

/** What has changed in files is looked at and taken back, over a core that a test plays. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h640dp-xhdpi")
class ChangesTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private val core = FakeCore()
    private val app get() = ApplicationProvider.getApplicationContext<CoyApp>()

    @Before
    fun connect() {
        rule.runOnUiThread { app.cores.add("pc", "Office", way = core.way) }
        rule.waitForIdle()
        core.online()
        core.sessions(add(0, session("a", "Release", folder = "/w/app")))
        settle()
        press("Release")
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
        rule.onNodeWithText(text, substring = true).performClick()
        settle()
    }

    private fun file(path: String, became: Became = Became.CHANGED, undone: Boolean = false) = ChangedFile(path, null, became, 3u, 1u, false, undone)

    private fun change(path: String, text: String) =
        Change(path, listOf(Hunk(path, false, listOf(ChangeLine(LineKind.REMOVED, 7u, null, "old"), ChangeLine(LineKind.ADDED, null, 7u, text)))), false)

    private fun say(key: String) = Say(key, emptyMap(), false)

    private fun turn(undone: Boolean = false, checkpoint: String? = "c1", working: Boolean = false, before: Int = 0) {
        val changes = TurnChanges(checkpoint, listOf(file("src/main.rs", undone = undone), file("notes.md", Became.ADDED, undone)), !undone, undone)
        val end = RowItem("e", null, RowContent.TurnEnd(Ending.DONE, 5_000u, null, changes, null))
        core.rows("a", rowsAt(0, before, reply("1", "It is done"), end), state = state(working = working))
        until("the end of the turn") { shows("2 files changed") }
    }

    @Test
    fun `the end of a turn leads to its files, and a file to its lines`() {
        core.onChange = { change(it, "new") }
        turn()
        press("2 files changed")
        assertTrue(shows("main.rs") && shows("src") && shows("Added"))
        assertTrue("nothing is read before somebody wants it", core.asked.none { it.startsWith("change") })
        press("main.rs")
        until("its lines") { shows("new") }
        assertTrue(shows("old") && shows("7"))
        press("main.rs")
        assertFalse("shut again", shows("old"))
        assertEquals(1, core.asked.count { it.startsWith("change") })
    }

    @Test
    fun `a turn is taken back and done again, and what stands in the way is said`() {
        turn()
        press("2 files changed")
        core.onUndo = { UndoTold(false, say("Nothing undone"), null, listOf("src/main.rs"), listOf(say("changed after this turn")), null) }
        press("Undo")
        until("the call") { "undo a c1" in core.asked }
        until("what came of it") { shows("Nothing undone") && shows("changed after this turn") }
        core.onUndo = { UndoTold(true, null, null, emptyList(), emptyList(), null) }
        turn(undone = true, before = 2)
        until("the way there again") { shows("Reapply") }
        press("Reapply")
        until("the call") { "reapply a c1" in core.asked }
        until("nothing to be said") { !shows("Nothing undone") }
    }

    @Test
    fun `nothing is taken back while a turn is at work`() {
        turn(working = true)
        press("2 files changed")
        rule.onNodeWithText("Undo").assertIsNotEnabled()
    }

    @Test
    fun `a computer that has kept nothing of a turn has no way to it`() {
        turn(checkpoint = null)
        press("2 files changed")
        assertFalse(shows("main.rs"))
    }

    @Test
    fun `the project is read, again after a failure, and a picture of it is shown`() {
        core.rows("a", rowsAt(0, 0, reply("1", "It is done")), state = state())
        until("the answer") { shows("It is done") }
        core.onProject = { throw PhoneFailure.Refused("busy", "no") }
        rule.onNodeWithContentDescription("Show more").performClick()
        settle()
        press("Changes")
        until("the failure") { shows("Try again") }
        val picture = ChangedFile("logo.png", null, Became.CHANGED, 0u, 0u, true, false)
        core.onProject = { ProjectChanges("main", listOf(file("src/main.rs"), picture), 12u) }
        press("Try again")
        until("the files") { shows("logo.png") && shows("main") }
        assertTrue(shows("12 more files"))
        press("logo.png")
        until("the picture itself") { "find a logo.png" in core.asked }
        rule.onNodeWithContentDescription("Back").performClick()
        settle()
        assertTrue("and back to the changes", shows("main.rs") && shows("main"))
    }

    @Test
    fun `all of a file is opened from its lines, and one without lines opens by itself`() {
        core.onChange = { if (it == "notes.md") null else change(it, "new") }
        turn()
        press("2 files changed")
        press("main.rs")
        until("its lines") { shows("new") }
        press("Open file")
        until("the file") { "find a src/main.rs" in core.asked }
        rule.onNodeWithContentDescription("Back").performClick()
        settle()
        press("notes.md")
        until("why its lines are not there") { shows("too large") }
        assertTrue("it has lines, so the person decides", "find a notes.md" !in core.asked && shows("Open file"))
    }

    @Test
    fun `a folder without a repository says so`() {
        core.rows("a", rowsAt(0, 0, reply("1", "It is done")), state = state())
        until("the answer") { shows("It is done") }
        rule.onNodeWithContentDescription("Show more").performClick()
        settle()
        press("Changes")
        until("what is missing") { shows("Git repository") }
    }
}
