package dev.dkk115.coy.ui

import android.os.Looper
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.test.core.app.ApplicationProvider
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.core.ContextUse
import dev.dkk115.coy.core.Doing
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.add
import dev.dkk115.coy.core.FakeCore.Companion.reply
import dev.dkk115.coy.core.FakeCore.Companion.rowsAt
import dev.dkk115.coy.core.FakeCore.Companion.session
import dev.dkk115.coy.core.FakeCore.Companion.state
import dev.dkk115.coy.core.Found
import dev.dkk115.coy.core.FoundSession
import dev.dkk115.coy.core.NotCompacted
import dev.dkk115.coy.core.Passage
import dev.dkk115.coy.core.PhoneFailure
import dev.dkk115.coy.core.RowEdit
import dev.dkk115.coy.store.turnByTurn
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

/** Finding a task again, giving it another name and putting its context together, over cores that a test plays. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h640dp-xhdpi")
class FindTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private val core = FakeCore()
    private val app get() = ApplicationProvider.getApplicationContext<CoyApp>()

    private fun found(id: String, title: String, archived: Boolean = false, passage: Passage? = null, at: Long = 1_000) =
        FoundSession(id, title, "", "/w/app", at, archived, passage)

    @Before
    fun connect() {
        rule.runOnUiThread { app.cores.add("pc", "Office", way = core.way) }
        rule.waitForIdle()
        core.online()
        core.sessions(add(0, session("a", "Release notes"), session("b", "Caf\u00e9 menu"), session("c", "Fonts")))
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

    private fun press(text: String) {
        until(text) { shows(text) }
        rule.onAllNodesWithText(text, substring = true).onLast().performClick()
        settle()
    }

    private fun find() {
        rule.onNodeWithContentDescription("Search conversations").performClick()
        settle()
    }

    private fun type(words: String) {
        rule.onNode(hasSetTextAction()).performTextReplacement(words)
        settle()
    }

    @Test
    fun `a title is found with every letter, whatever its case and form`() {
        find()
        type("NOTES rel")
        assertTrue(shows("Release notes") && !shows("Fonts"))
        type("cafe\u0301")
        assertTrue(shows("Caf\u00e9 menu"))
        assertTrue("nobody was asked for that", core.asked.none { it.startsWith("search") })
        press("Caf\u00e9 menu")
        until("the conversation") { "open b" in core.asked }
    }

    @Test
    fun `titles beyond the list are found as well, part by part, and the list says how one is called now`() {
        val second = CompletableDeferred<Found>()
        core.onEvery = { after ->
            if (after == null) Found(listOf(found("a", "Release plan"), found("o", "Old release", archived = true)), "p2") else second.await()
        }
        find()
        type("release")
        until("the first part") { shows("Old release") }
        assertTrue("its name in the list is newer", shows("Release notes") && !shows("Release plan"))
        assertTrue("more is on its way", shows("Loading"))
        second.complete(Found(listOf(found("p", "Release of 2025")), null))
        until("the second") { shows("Release of 2025") }
        type("releas")
        settle()
        assertFalse(shows("Loading"))
        assertEquals("they are read once", 2, core.asked.count { it.startsWith("every") })
        press("Old release")
        until("it comes back") { "unarchive o" in core.asked }
        until("the conversation") { "open o" in core.asked }
    }

    @Test
    fun `what was said is looked for when it is asked for, and other words make that void`() {
        core.onSearch = { listOf(found("a", "Release notes", passage = Passage("the tag is made by hand", true)), found("z", "Old one", archived = true)) }
        find()
        type("tag")
        rule.onNode(hasSetTextAction()).performImeAction()
        until("the passage") { shows("the tag is made by hand") }
        assertTrue("search tag" in core.asked)
        assertTrue(shows("Old one") && shows("Archived"))
        type("tags")
        assertFalse(shows("the tag is made by hand"))
        core.onSearch = { throw PhoneFailure.Refused("searchUnavailable", "no") }
        press("Search in what was said")
        until("why") { shows("The conversations cannot be searched at the moment.") }
        assertFalse(shows("No matching conversations"))
        core.onSearch = { emptyList() }
        type("tagss")
        press("Search in what was said")
        until("nothing") { shows("No matching conversations") }
    }

    @Test
    fun `archived ones stand there before anything is typed, in parts, and come back`() {
        core.onArchived =
            { after ->
                if (after ==
                    null
                ) {
                    Found(listOf(found("x", "Old one", archived = true, at = 2_000)), "p2")
                } else {
                    Found(listOf(found("y", "Older one", archived = true)), null)
                }
            }
        find()
        until("the first part") { shows("Old one") }
        press("Show older tasks")
        until("the second") { shows("Older one") }
        assertFalse(shows("Show older tasks"))
        rule.onNodeWithText("Older one").performTouchInput { longClick() }
        settle()
        press("Unarchive")
        until("the call") { "unarchive y" in core.asked }
        until("it has left") { !shows("Older one") }
        core.onUnarchive = { throw PhoneFailure.Refused("busy", "no") }
        press("Old one")
        until("why") { shows("Couldn’t be brought back") }
        assertTrue("it is not opened", core.asked.none { it == "open x" })
        core.onUnarchive = {}
        press("Old one")
        until("the conversation") { "open x" in core.asked }
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        settle()
        assertEquals("whoever comes back finds the page as it was", 2, core.asked.count { it.startsWith("archived") })
    }

    @Test
    fun `without archived ones and with a computer that does not say, both are told apart`() {
        find()
        until("nothing") { shows("No archived conversations") }
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        settle()
        core.onArchived = { throw PhoneFailure.Refused("busy", "no") }
        find()
        until("why") { shows("Couldn’t load the archived conversations") }
        assertFalse(shows("No archived conversations"))
    }

    @Test
    fun `a conversation gets another name from the list and from its head`() {
        rule.onNodeWithText("Fonts").performTouchInput { longClick() }
        settle()
        press("Rename")
        rule.onAllNodesWithContentDescription("Title").onLast().performTextReplacement("Letters")
        press("Save")
        until("the call") { "rename c Letters" in core.asked }
        rule.onNodeWithText("Release notes").performClick()
        settle()
        core.rows("a", rowsAt(0, 0, reply("1", "Hello there")), state = state())
        until("the answer") { shows("Hello there") }
        rule.onNodeWithContentDescription("Show more").performClick()
        settle()
        press("Rename")
        press("Save")
        assertEquals("the same name is no change", 1, core.asked.count { it.startsWith("rename") })
    }

    /** The computer tells how the first conversation stands, and the person opens the sheet about what it uses. */
    private fun usage(vararg rows: RowEdit, doing: Doing? = null) {
        val use = ContextUse("68k", "200k", 34u, false, emptyList(), null, byPlan = true, compacts = true)
        core.rows("a", *rows, state = state(use = use, working = doing != null, doing = doing))
        until("the ring") { rule.onAllNodesWithContentDescription("34", substring = true).fetchSemanticsNodes().isNotEmpty() }
        rule.onNodeWithContentDescription("34", substring = true).performClick()
        settle()
    }

    @Test
    fun `the conversation is back at once and says that its context is put together`() {
        val ends = CompletableDeferred<Unit>()
        core.onCompact = {
            ends.await()
            null
        }
        rule.onNodeWithText("Release notes").performClick()
        settle()
        usage(rowsAt(0, 0, reply("1", "Hello there")))
        press("Compact context")
        until("the end of the sheet, while the computer is at it") { !shows("Context usage") }
        assertTrue("before the computer has told of it", shows("Compacting conversation"))
        // Whoever looks again finds that it goes on.
        usage(doing = Doing("compacting", System.currentTimeMillis(), null, quiet = false, retry = null))
        assertFalse(shows("Compact context"))
        rule.onAllNodesWithText("Compacting conversation").onLast().assertIsNotEnabled().performClick()
        assertEquals(1, core.asked.count { it == "compact a" })
        ends.complete(Unit)
        usage()
        until("another one") { shows("Compact context") && !shows("Compacting conversation") }
    }

    @Test
    fun `a computer that could not put the context together is told of where the person is`() {
        core.onCompact = { NotCompacted("Overloaded") }
        rule.onNodeWithText("Release notes").performClick()
        settle()
        usage(rowsAt(0, 0, reply("1", "Hello there")))
        press("Compact context")
        until("why") { shows("Compact failed") && shows("Overloaded") }
        assertFalse(shows("Context usage") || shows("Compacting conversation"))
        press("OK")
        assertFalse(shows("Compact failed"))
        core.onCompact = { throw PhoneFailure.Refused("undoPending", "An undo is pending") }
        usage()
        press("Compact context")
        until("that it was refused") { shows("Compact failed") }
        assertFalse("the core's words for programs", shows("undo"))
        press("OK")
        // Nobody knows how that went, and the computer tells of it when it is back.
        core.onCompact = { throw PhoneFailure.Lost() }
        usage()
        press("Compact context")
        until("the end of the sheet") { !shows("Context usage") }
        assertFalse(shows("Compact failed") || shows("Compacting conversation"))
        assertEquals(3, core.asked.count { it == "compact a" })
    }

    @Test
    fun `what several computers found is told by turns`() {
        assertEquals(listOf("a1", "b1", "a2", "a3"), turnByTurn(listOf(listOf("a1", "a2", "a3"), listOf("b1"), emptyList())))
    }
}
