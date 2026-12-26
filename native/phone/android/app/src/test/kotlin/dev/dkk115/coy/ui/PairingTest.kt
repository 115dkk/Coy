package dev.dkk115.coy.ui

import android.Manifest
import android.os.Looper
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.test.core.app.ApplicationProvider
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.TestApp
import dev.dkk115.coy.core.LocalNetwork
import dev.dkk115.coy.core.ReachFailure
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.util.concurrent.TimeUnit

/** A computer is connected in the app as it is; the camera is the one thing that a test plays. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h640dp-xhdpi")
class PairingTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private val app get() = ApplicationProvider.getApplicationContext<TestApp>()

    private fun settle() = repeat(3) {
        shadowOf(Looper.getMainLooper()).idle()
        rule.waitForIdle()
    }

    /** The digits are there, and the computer does not answer without them. */
    private fun digits() {
        app.book.digits.complete("482913")
        shadowOf(Looper.getMainLooper()).idleFor(500, TimeUnit.MILLISECONDS)
        settle()
    }

    private fun tap(text: String) {
        rule.onNodeWithText(text).performClick()
        settle()
    }

    private fun shows(text: String) = rule.onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty()

    private fun camera(text: String) {
        rule.runOnUiThread { app.pairer.read(text) }
        settle()
    }

    private fun allow(vararg permissions: String) = shadowOf(app).grantPermissions(*permissions)

    @Test
    fun `from the first page to the list, over a phone that is turned meanwhile`() {
        allow(Manifest.permission.CAMERA, LocalNetwork.PERMISSION, Manifest.permission.POST_NOTIFICATIONS)
        app.network.look()
        settle()
        tap("Connect a computer")
        camera("coy-pair:1:Office")
        rule.onNodeWithText("Connecting to the computer").assertIsDisplayed()
        digits()
        rule.onNodeWithContentDescription("4, 8, 2, 9, 1, 3").assertIsDisplayed()
        rule.activityRule.scenario.recreate()
        settle()
        rule.onNodeWithContentDescription("4, 8, 2, 9, 1, 3").assertIsDisplayed()
        assertTrue("nobody has cancelled it", app.book.cancelled.isEmpty())
        app.book.verdict.complete(Unit)
        settle()
        rule.onNodeWithText("Connected to Office").assertIsDisplayed()
        tap("Get started")
        rule.onNodeWithText("Office").assertIsDisplayed()
        assertEquals("the app is connected to it", 1, app.book.cores.getValue("Office").told.size)
    }

    @Test
    fun `whoever goes back has cancelled, and stands on the first page`() {
        allow(Manifest.permission.CAMERA, LocalNetwork.PERMISSION)
        app.network.look()
        settle()
        tap("Connect a computer")
        camera("coy-pair:1:Office")
        digits()
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        settle()
        assertEquals(listOf("Office"), app.book.cancelled)
        rule.onNodeWithText("Connect a computer").assertIsDisplayed()
    }

    @Test
    fun `a refusal at the computer says so, and leads to another code`() {
        allow(Manifest.permission.CAMERA, LocalNetwork.PERMISSION)
        app.network.look()
        settle()
        tap("Connect a computer")
        camera("coy-pair:1:Office")
        app.book.digits.completeExceptionally(ReachFailure.Refused())
        settle()
        assertTrue(shows("because the numbers differed"))
        tap("Scan a new code")
        assertTrue(!shows("because the numbers differed"))
    }

    @Test
    fun `without leave for the network the page says what it is for, and nothing is dialled`() {
        allow(Manifest.permission.CAMERA)
        tap("Connect a computer")
        camera("coy-pair:1:Office")
        rule.onNodeWithText("Allow access to the local network").assertIsDisplayed()
        allow(LocalNetwork.PERMISSION)
        rule.runOnUiThread { app.network.look() }
        settle()
        rule.onNodeWithText("Connecting to the computer").assertIsDisplayed()
    }

    @Test
    fun `without the camera it says what the camera is for`() {
        tap("Connect a computer")
        rule.onNodeWithText("Allow access to the camera").assertIsDisplayed()
    }
}
