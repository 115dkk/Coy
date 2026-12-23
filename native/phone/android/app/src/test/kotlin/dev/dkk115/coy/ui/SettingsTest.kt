package dev.dkk115.coy.ui

import android.os.Looper
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextReplacement
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ApplicationProvider
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.TestApp
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.add
import dev.dkk115.coy.core.FakeCore.Companion.session
import dev.dkk115.coy.core.Paired
import dev.dkk115.coy.store.Lock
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

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h640dp-xhdpi")
class SettingsTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private val app get() = ApplicationProvider.getApplicationContext<TestApp>()
    private lateinit var core: FakeCore

    @Before
    fun connect() {
        rule.runOnUiThread {
            app.book.paired["pc"] = Paired("pc", "a", "Office", 0)
            app.computers.paired(app.book.paired.getValue("pc"))
        }
        settle()
        core = app.book.cores.getValue("pc")
        core.online()
        core.sessions(add(0, session("a", "Release")))
        settle()
    }

    private fun settle() = repeat(3) {
        shadowOf(Looper.getMainLooper()).idle()
        rule.waitForIdle()
    }

    private fun tap(text: String) {
        rule.onNodeWithText(text).performScrollTo().performClick()
        settle()
    }

    private fun shows(text: String) = rule.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty()

    private fun settings() {
        rule.onNodeWithContentDescription("Settings").performClick()
        settle()
    }

    private fun away(ms: Long) {
        rule.activityRule.scenario.moveToState(Lifecycle.State.CREATED)
        ShadowSystemClock.advanceBy(Duration.ofMillis(ms))
        rule.activityRule.scenario.moveToState(Lifecycle.State.RESUMED)
        settle()
    }

    @Test
    fun `a computer is renamed, and removed after one question`() {
        settings()
        tap("Office")
        rule.onNode(hasSetTextAction()).performTextReplacement("Kitchen")
        settle()
        tap("Save")
        assertEquals("Kitchen", app.cores.computers.value.single().name)
        assertFalse("there is nothing to be saved any more", shows("Save"))
        tap("Remove from this phone")
        assertTrue("it is still there", app.book.paired.isNotEmpty())
        rule.onNodeWithText("Remove").performClick()
        settle()
        assertTrue(app.book.paired.isEmpty())
        rule.onNodeWithText("Connect a computer").assertIsDisplayed()
    }

    @Test
    fun `the lock comes on with the owner's finger, and closes the app after a minute`() {
        settings()
        rule.onNodeWithText("App lock").performScrollTo().performClick()
        settle()
        assertEquals(listOf("Turn on app lock"), app.asked)
        assertFalse("nobody has said yes", app.lock.on.value)
        rule.runOnUiThread { app.opens() }
        settle()
        assertTrue(app.lock.on.value)
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        settle()
        away(Lock.AWAY_MS - 1_000)
        assertTrue(shows("Release"))
        away(Lock.AWAY_MS)
        rule.onNodeWithText("Coy is locked").assertIsDisplayed()
        assertFalse("nothing of it is behind", shows("Release"))
        assertEquals("it asks by itself", 2, app.asked.size)
        rule.runOnUiThread { app.opens() }
        settle()
        assertTrue("where the person was", shows("Release"))
    }
}
