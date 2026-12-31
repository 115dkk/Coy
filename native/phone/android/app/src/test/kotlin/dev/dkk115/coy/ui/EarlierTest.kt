package dev.dkk115.coy.ui

import android.os.Looper
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeDown
import androidx.test.core.app.ApplicationProvider
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.add
import dev.dkk115.coy.core.FakeCore.Companion.reply
import dev.dkk115.coy.core.FakeCore.Companion.rowsAt
import dev.dkk115.coy.core.FakeCore.Companion.session
import dev.dkk115.coy.core.FakeCore.Companion.state
import dev.dkk115.coy.core.Older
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

/** The messages before those that the computer has sent, which come when the first of them is near. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h640dp-xhdpi")
class EarlierTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private val core = FakeCore()
    private val app get() = ApplicationProvider.getApplicationContext<CoyApp>()

    @Before
    fun connect() {
        rule.runOnUiThread { app.cores.add("pc", "Office", way = core.way) }
        rule.waitForIdle()
        core.online()
        core.sessions(add(0, session("a", "Release")))
        settle()
        rule.onNodeWithText("Release", substring = true).performClick()
        settle()
    }

    private fun settle() = repeat(3) {
        shadowOf(Looper.getMainLooper()).idle()
        rule.waitForIdle()
        rule.mainClock.advanceTimeBy(300)
    }

    private fun shows(text: String) = rule.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty()

    /** What the computer tells comes over another thread. */
    private fun until(text: String) = rule.waitUntil(text, 5_000) {
        shadowOf(Looper.getMainLooper()).idle()
        shows(text)
    }

    private fun up() {
        rule.onNode(hasScrollToIndexAction()).performTouchInput { swipeDown(durationMillis = 400) }
        settle()
    }

    private fun asked() = core.asked.count { it == "older a" }

    private val later = Array(60) { reply("later$it", "Later $it") }

    @Test
    fun `earlier messages are asked for near the first one, and what is read stays where it is`() {
        core.rows("a", rowsAt(0, 0, *later), state = state().copy(older = Older.MORE))
        until("Later 59")
        settle()
        assertEquals("the first message is far away", 0, asked())
        var swipes = 0
        while (asked() == 0 && swipes++ < 20) up()
        assertEquals(1, asked())
        core.rows("a", state = state().copy(older = Older.READING))
        settle()
        val read = (0..59).first { shows("Later $it") }

        // More than the list finds its place among by itself.
        core.rows("a", rowsAt(0, 0, *Array(200) { reply("early$it", "Early $it") }), state = state())
        repeat(3) { settle() }
        assertTrue("what was read is still there", shows("Later $read"))
        assertFalse(shows("Early 0"))
        up()
        assertTrue("and what came goes before it", (150..199).any { shows("Early $it") })
        assertEquals("there are none before those", 1, asked())
    }

    @Test
    fun `earlier messages that did not come are asked for by a press`() {
        core.rows("a", rowsAt(0, 0, *later.copyOf(3).requireNoNulls()), state = state().copy(older = Older.FAILED))
        until("Earlier messages could not be loaded")
        assertEquals(0, asked())
        rule.onNodeWithText("Try again").performClick()
        settle()
        assertEquals(1, asked())
        core.rows("a", state = state().copy(older = Older.READING))
        until("Loading earlier messages")
    }
}
