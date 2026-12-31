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
import androidx.test.core.app.ApplicationProvider
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.core.Asked
import dev.dkk115.coy.core.Back
import dev.dkk115.coy.core.Branch
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.add
import dev.dkk115.coy.core.FakeCore.Companion.end
import dev.dkk115.coy.core.FakeCore.Companion.person
import dev.dkk115.coy.core.FakeCore.Companion.reply
import dev.dkk115.coy.core.FakeCore.Companion.rowsAt
import dev.dkk115.coy.core.FakeCore.Companion.session
import dev.dkk115.coy.core.FakeCore.Companion.state
import dev.dkk115.coy.core.Goal
import dev.dkk115.coy.core.GoalState
import dev.dkk115.coy.core.GoingBack
import dev.dkk115.coy.core.Left
import dev.dkk115.coy.core.PhoneFailure
import dev.dkk115.coy.core.Returned
import dev.dkk115.coy.core.ReturnedFile
import dev.dkk115.coy.core.Say
import dev.dkk115.coy.core.Told
import dev.dkk115.coy.core.Undo
import dev.dkk115.coy.core.WayBack
import dev.dkk115.coy.core.WentBack
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.store.Inside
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
import java.io.File
import dev.dkk115.coy.core.About as Item

/** Going back to a message, on from it in a new conversation, and the goal of one, over a core that a test plays. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h640dp-xhdpi")
class ReturnTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private val core = FakeCore()
    private val app get() = ApplicationProvider.getApplicationContext<CoyApp>()
    private val a = SessionRef("pc", "a")

    @Before
    fun connect() {
        rule.runOnUiThread { app.cores.add("pc", "Office", way = core.way) }
        rule.waitForIdle()
        core.online()
        core.sessions(add(0, session("a", "Release")))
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

    private fun menu(entry: String) {
        rule.onNodeWithContentDescription("Show more").performClick()
        settle()
        press(entry)
    }

    private fun say(key: String, vararg given: Pair<String, String>) = Say(key, given.toMap(), false)

    private fun talk(working: Boolean = false, goal: Goal? = null, undo: Undo? = null, saved: Boolean = true) {
        val now = state(working = working).copy(goal = goal, undo = undo)
        val rows = rowsAt(0, 0, person("u", "Write the notes", returns = true), reply("1", "It is done", branches = saved), end("e"))
        core.rows("a", rows, state = now)
        until("the answer") { shows("It is done") }
    }

    private val files = Back.Undo("p1", "t1", true)
    private val question =
        Asked(
            listOf(Item(Say("notes.md", emptyMap(), true), say("Changed by hand"))),
            emptyList(),
            emptyList(),
            listOf(WayBack(say("Undo the conversation only"), Back.Undo("p1", "t1", false)), WayBack(say("Undo the files too"), files)),
        )

    @Test
    fun `a message is touched, looked at and gone back to, and its words are in the field again`() {
        core.onOutlook = { GoingBack.Ask(question) }
        core.onBack = { WentBack(Returned("Write the notes", listOf(ReturnedFile("big.zip", "application/zip", null)), true), null, null, null) }
        talk()
        assertFalse(shows("Edit message"))
        press("Write the notes")
        press("Edit message")
        until("the question") { shows("Undo the files too") }
        assertTrue("which files", shows("notes.md") && shows("Changed by hand"))
        assertTrue("nothing is done before the choice", core.asked.none { it.startsWith("back") })
        press("Undo the files too")
        until("the words") { app.drafts.message(a).text.toString() == "Write the notes" }
        assertEquals("back a $files", core.asked.last { it.startsWith("back") })
        assertTrue("a file that cannot be sent again is named", shows("big.zip"))
        press("Close")
        assertFalse(shows("big.zip"))
    }

    @Test
    fun `the pictures and files of the message come back with it`() {
        val picture = checkNotNull(javaClass.getResourceAsStream("/pictures/still.png")).readBytes()
        val files = listOf(ReturnedFile("still.png", "image/png", picture), ReturnedFile("notes.txt", "text/plain", "Some notes".toByteArray()))
        core.onOutlook = { GoingBack.Ask(question) }
        core.onBack = { WentBack(Returned("Write the notes", files, false), null, null, null) }
        talk()
        press("Write the notes")
        press("Edit message")
        until("the question") { shows("Undo the files too") }
        press("Undo the files too")
        val pieces = { app.attaching.all.value[Slot.Talk(a)].orEmpty() }
        until("both") { pieces().size == 2 && pieces().firstNotNullOfOrNull { it.inside }?.state == Inside.State.Ready }
        until("the file on its way") { core.files.last().sent.map { it.name } == listOf("notes.txt") }
        val copy = File(core.files.last().sent.single().source)
        assertEquals("a copy of the app's own", "Some notes", copy.readText())
        assertFalse(shows("have to be attached again"))
    }

    @Test
    fun `a conversation that has gone on meanwhile is asked about anew`() {
        core.onOutlook = { GoingBack.Ask(question) }
        val anew = question.copy(notes = listOf(say("The conversation has changed in the meantime. Look again at what would go.")))
        core.onBack = { WentBack(null, null, null, GoingBack.Ask(anew)) }
        talk()
        press("Write the notes")
        press("Edit message")
        until("the question") { shows("Undo the conversation only") }
        press("Undo the conversation only")
        until("the next one") { shows("has changed in the meantime") }
        assertTrue("the choice is there again", shows("Undo the files too"))
        assertEquals("", app.drafts.message(a).text.toString())
    }

    @Test
    fun `a refusal says why, also when the connection was lost`() {
        core.onOutlook = { GoingBack.Refused(Told(say("Couldn’t undo"), say("the turn is still running"), emptyList())) }
        talk()
        press("Write the notes")
        press("Edit message")
        until("why") { shows("the turn is still running") }
        press("Close")
        core.onOutlook = { throw PhoneFailure.Lost() }
        press("Edit message")
        until("the loss") { shows("connection lost") }
    }

    @Test
    fun `nothing is gone back to while a turn is at work`() {
        talk(working = true)
        press("Write the notes")
        rule.onNodeWithText("Edit message").assertIsNotEnabled()
        rule.onNodeWithText("Continue in a new task from here").assertIsNotEnabled()
        rule.onNodeWithContentDescription("Continue in a new task from here").assertIsNotEnabled()
    }

    @Test
    fun `a new conversation goes on from a message, with its words in the field`() {
        core.onBranch = { Branch.Opened(session("b", "Release"), Returned("Write the notes", emptyList(), false)) }
        talk()
        press("Write the notes")
        press("Continue in a new task from here")
        until("the new one") { "open b" in core.asked }
        assertEquals("Write the notes", app.drafts.message(SessionRef("pc", "b")).text.toString())
        assertEquals("this one stays as it is", "", app.drafts.message(a).text.toString())
    }

    @Test
    fun `a new conversation goes on from an answer, by the end of its turn and with an empty field`() {
        core.onBranch = { Branch.Opened(session("b", "Release"), null) }
        talk()
        rule.onNodeWithContentDescription("Continue in a new task from here").performClick()
        until("the new one") { "open b" in core.asked }
        assertEquals("branch a e", core.asked.last { it.startsWith("branch") })
        assertEquals("", app.drafts.message(SessionRef("pc", "b")).text.toString())
    }

    @Test
    fun `an answer that is not saved is copied and not gone on from`() {
        talk(saved = false)
        rule.onNodeWithContentDescription("Copy response").assertExists()
        rule.onNodeWithContentDescription("Continue in a new task from here").assertDoesNotExist()
    }

    @Test
    fun `an undo that waits is gone on with or given up`() {
        val told = Told(say("Couldn’t undo"), say("a file is missing"), emptyList())
        talk(undo = Undo("op", false, true, Left.Stuck(told)))
        until("what is the matter") { shows("a file is missing") }
        press("Try again")
        until("the call") { "settle a op true" in core.asked }
        press("Cancel undo")
        until("the other") { "settle a op false" in core.asked }
    }

    private fun goal(state: GoalState, since: Long? = null) = Goal("All tests pass", state, 3u, 3_600_000, 725_000, since)

    @Test
    fun `a goal is set, stands over the field, and is paused and ended`() {
        talk()
        menu("Set a goal")
        rule.onAllNodes(hasSetTextAction()).onLast().performTextInput("All tests pass")
        settle()
        press("3h")
        press("Start goal")
        until("the call") { "goal a All tests pass 180" in core.asked }
        core.rows("a", state = state(working = true).copy(goal = goal(GoalState.Active, since = 0)))
        until("its line") { shows("All tests pass") && shows("In progress") }
        press("All tests pass")
        press("Pause")
        until("the call") { "goal a PAUSE" in core.asked }
        press("End goal")
        assertTrue("it is asked first", core.asked.none { it == "goal a END" } && shows("this conversation has no goal any more."))
        rule.onAllNodes(hasText("End goal")).onLast().performClick()
        until("the call") { "goal a END" in core.asked }
    }

    @Test
    fun `an agent that waits for a word gets one, and a reached goal is put away`() {
        talk(goal = goal(GoalState.Active))
        rule.mainClock.advanceTimeBy(3_000)
        until("that it stands still") { shows("Stands still until you write") }
        press("All tests pass")
        rule.mainClock.advanceTimeBy(3_000)
        settle()
        press("Continue")
        until("the message") { core.asked.any { it == "send a Keep working towards the goal." } }
        core.rows("a", state = state().copy(goal = goal(GoalState.Reached)))
        until("that it is reached") { shows("Reached") }
        press("Dismiss goal")
        until("the call") { "goal a PUT_AWAY" in core.asked }
    }
}
