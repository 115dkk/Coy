package dev.dkk115.coy.ui

import android.os.Looper
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performFirstLinkClick
import androidx.test.core.app.ApplicationProvider
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.add
import dev.dkk115.coy.core.FakeCore.Companion.reply
import dev.dkk115.coy.core.FakeCore.Companion.rowsAt
import dev.dkk115.coy.core.FakeCore.Companion.session
import dev.dkk115.coy.core.FakePage
import dev.dkk115.coy.core.PageRefusal
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** From an address in a conversation to the page on the computer and back. The page itself is a matter of the system's browser: the lab opens one. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h800dp-xhdpi")
class PageTest {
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

    private fun settle() = repeat(4) {
        shadowOf(Looper.getMainLooper()).idle()
        rule.waitForIdle()
        rule.mainClock.advanceTimeBy(300)
    }

    private fun there(text: String) = rule.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty()

    /** What the computer tells comes over another thread. */
    private fun until(text: String) = rule.waitUntil(text, 5_000) {
        shadowOf(Looper.getMainLooper()).idle()
        there(text)
    }

    private fun says(text: String) {
        core.rows("a", rowsAt(0, 0, reply("r", text)))
        until(text)
        settle()
    }

    private fun press(text: String) {
        rule.onNodeWithText(text, substring = true).performFirstLinkClick()
        settle()
    }

    private val started get() = shadowOf(rule.activity).nextStartedActivity

    @Test
    fun `an address of the computer opens here, and back leads to the conversation`() {
        says("It runs at http://localhost:5173/start now.")
        press("It runs at")
        until("No server is running at this address")
        assertEquals("page 5173", core.asked.last { it.startsWith("page") })
        assertTrue("where it would be", there("localhost:5173/start"))
        assertNull("no other app was asked", started)
        rule.onNodeWithContentDescription("Close").performClick()
        settle()
        assertTrue(there("It runs at http://localhost:5173/start now."))
    }

    @Test
    fun `an address of anywhere else goes to the browser`() {
        says("See https://example.com/a for more.")
        press("See ")
        assertEquals("https://example.com/a", started?.dataString)
        assertTrue("nothing was asked of the computer", core.asked.none { it.startsWith("page") })
    }

    @Test
    fun `it says why there is no page, and asks again only where that can help`() {
        says("Open http://0.0.0.0:3000/")
        var refusal: () -> PageRefusal = { PageRefusal.TooOld() }
        core.onPage = { throw refusal() }
        press("Open")
        until("Update Coy on Office")
        assertTrue(!there("Try again"))
        rule.onNodeWithContentDescription("Close").performClick()
        settle()
        refusal = { PageRefusal.Own() }
        press("Open")
        until("Coy uses this address itself, so it cannot be opened")
        assertTrue(!there("Try again"))
        rule.onNodeWithContentDescription("Close").performClick()
        settle()
        refusal = { PageRefusal.Unreachable() }
        press("Open")
        until("Not connected")
        assertTrue("as a browser writes it", there("localhost:3000"))
        refusal = { PageRefusal.Failed() }
        rule.onNodeWithText("Try again").performClick()
        until("The page could not be opened")
    }

    @Test
    fun `a phone whose WebView cannot take the way says what to update, and lets go of it`() {
        says("Open http://localhost:3000/")
        val way = FakePage()
        core.onPage = { way }
        press("Open")
        until("Update Android System WebView on the phone")
        assertTrue(way.isOver)
    }
}
