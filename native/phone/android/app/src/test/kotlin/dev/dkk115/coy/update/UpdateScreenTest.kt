package dev.dkk115.coy.update

import android.app.NotificationManager
import android.content.Context
import android.content.Intent
import android.os.Looper
import android.provider.Settings
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ApplicationProvider
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.TestApp
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.telling.StartReceiver
import dev.dkk115.coy.ui.Place
import kotlinx.coroutines.Dispatchers
import org.json.JSONArray
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.ExternalResource
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.io.File

/** The whole app over releases and an installer that a test plays: from the mark on the first page to the hand-over to Android. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h640dp-xhdpi")
class UpdateScreenTest {
    private val app get() = ApplicationProvider.getApplicationContext<TestApp>()
    private val server = Server()
    private val packages = FakePackages()
    private val steps = ArrayList<String>()
    private var list = JSONArray().put(release("0.2.0", "${server.address}/apk"))

    private val installer =
        object : Installer {
            override fun clean() = Unit

            override fun stage(file: File) = 1.also { steps += "stage" }

            override fun commit(id: Int) {
                steps += "commit"
            }

            override fun abandon(id: Int) {
                steps += "abandon"
            }

            override fun show(question: Intent) = Unit
        }

    @get:Rule(order = 0)
    val releases =
        object : ExternalResource() {
            override fun before() {
                server.reply = { if (it.requestURI.path == "/list") it.send(200, list.toString()) else it.send(200, "abcdef") }
                app.renews = {
                    Updates(
                        app,
                        app.scope,
                        { true },
                        { true },
                        server.source,
                        packages,
                        installer,
                        { 100 },
                        { 0 },
                        "0.1.0",
                        Dispatchers.IO,
                    )
                }
            }

            override fun after() = server.close()
        }

    @get:Rule(order = 1)
    val rule = createAndroidComposeRule<MainActivity>()

    @Before
    fun connect() {
        val core = FakeCore()
        rule.runOnUiThread { app.cores.add("pc", "Office", way = core.way) }
        core.online()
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

    private fun press(text: String) {
        rule.onAllNodesWithText(text).onFirst().performScrollTo().performClick()
        settle()
    }

    private val marked get() = rule.onAllNodesWithContentDescription("Settings, There is a new version").fetchSemanticsNodes().isNotEmpty()

    private fun about() {
        rule.runOnUiThread { app.going.value = Place.About }
        until("the page") { shows("Updates") }
    }

    @Test
    fun `a newer version is marked on the first page, and one press installs it`() {
        until("the mark") { marked }
        assertEquals("nothing is fetched before the press", emptyList<String>(), steps)
        rule.onNodeWithContentDescription("Settings, There is a new version").performClick()
        until("the version") { shows("New version 0.2.0") && shows("6\u00a0B") }
        press("Update")
        until("the hand-over") { steps == listOf("stage", "commit") }
        until("what comes of it") { shows("Coy restarts when it is installed.") }
    }

    @Test
    fun `what is missing is Android's leave, and the update goes on once it is given`() {
        packages.leave = false
        until("the mark") { marked }
        rule.runOnUiThread { app.going.value = Place.Settings }
        until("the version") { shows("New version 0.2.0") }
        press("Update")
        until("what to do") { shows("needs permission to install apps") }
        press("Open phone settings")
        val settings = shadowOf(app).nextStartedActivity
        assertEquals(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, settings.action)
        assertEquals("package:${app.packageName}", settings.dataString)
        rule.activityRule.scenario.moveToState(Lifecycle.State.CREATED)
        packages.leave = true
        rule.activityRule.scenario.moveToState(Lifecycle.State.RESUMED)
        until("the hand-over") { steps == listOf("stage", "commit") }
    }

    @Test
    fun `whoever does not give the leave can take the press back`() {
        packages.leave = false
        until("the mark") { marked }
        rule.runOnUiThread { app.going.value = Place.Settings }
        until("the version") { shows("New version 0.2.0") }
        press("Update")
        press("Cancel")
        assertFalse(shows("needs permission to install apps"))
        assertTrue(shows("New version 0.2.0") && steps.isEmpty())
    }

    @Test
    fun `the page of the app asks when it is told to, and leaves it when it is switched off`() {
        until("the first answer") { app.updates.state.value is Update.Found }
        about()
        press("What is new")
        until("the news") { shows("Next") }
        press("Close")
        rule.onNodeWithText("Check automatically").performScrollTo().performClick()
        settle()
        assertFalse(app.updates.looks.value)
    }

    @Test
    fun `an update is told where the person can see it`() {
        app.getSharedPreferences("updates", Context.MODE_PRIVATE).edit().putString("pressed", "0.1.0").commit()
        rule.runOnUiThread { StartReceiver().onReceive(app, Intent(Intent.ACTION_MY_PACKAGE_REPLACED)) }
        until("the line") { shows("Updated to version 0.1.0") }
        val notes = shadowOf(app.getSystemService(NotificationManager::class.java)).allNotifications
        assertEquals(listOf("Updated to version 0.1.0"), notes.map { it.extras.getString("android.title") })
        repeat(30) { rule.mainClock.advanceTimeBy(1_000) }
        settle()
        until("its end") { !shows("Updated to version 0.1.0") }
    }
}
