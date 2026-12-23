package dev.dkk115.coy.ui

import android.os.Looper
import androidx.compose.ui.test.click
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.ExperimentalRoborazziApi
import com.github.takahirom.roborazzi.captureScreenRoboImage
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.core.Ways
import dev.dkk115.coy.core.phoneSettings
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowLog
import org.robolectric.shadows.ShadowSystemClock
import java.io.File
import java.time.Duration

/**
 * The whole app over the Rust library and a core that runs, as `scripts/phone/app-with-core.mjs` starts them. Without those it is skipped. The
 * library is the one for this machine: what only Android's own can show stays for a device.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "ko-rKR-w412dp-h915dp-night-xhdpi")
class RealCoreTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private val app get() = ApplicationProvider.getApplicationContext<CoyApp>()
    private var taken = 0

    @Before
    fun connect() {
        val (port, token, version) = System.getProperty("coy.core").orEmpty().split(' ').also { assumeTrue("no core runs", it.size == 3) }
        rule.runOnUiThread { app.cores.add("pc", "회사 PC", way = Ways.loopback("pc", "회사 PC", port.toInt(), token, version, phoneSettings(app, version))) }
    }

    private fun settle() {
        shadowOf(Looper.getMainLooper()).idle()
        rule.waitForIdle()
    }

    private fun until(what: String, there: () -> Boolean) {
        val end = System.nanoTime() + 60_000_000_000
        while (!there()) {
            if (System.nanoTime() > end) {
                picture("without-$what".replace(' ', '-'))
                fail("$what did not come; sent: ${app.outbox.all.value}; noted: ${ShadowLog.getLogsForTag("Coy").map { it.msg }}")
            }
            Thread.sleep(20)
            ShadowSystemClock.advanceBy(Duration.ofMillis(20))
            settle()
        }
    }

    private fun shows(text: String) = rule.onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty()

    @OptIn(ExperimentalRoborazziApi::class)
    private fun picture(name: String) {
        settle()
        System.getProperty("coy.pictures")?.let { captureScreenRoboImage(File(it, "real-${++taken}-$name.png").path) }
    }

    @Test
    fun `a task is started, allowed, answered and gone on with`() {
        until("the computer") { app.cores.computers.value.single().run { there && known } }
        picture("home")
        rule.onNodeWithContentDescription("새 작업").performClick()
        settle()
        rule.onNode(hasSetTextAction()).performTextInput("Build it 만들어 주세요")
        settle()
        rule.onNodeWithText("시작").performClick()
        until("the request") { shows("허용") }
        picture("asked")
        ShadowSystemClock.advanceBy(Duration.ofSeconds(1))
        settle()
        rule.onNodeWithText("허용").performTouchInput { click() }
        until("the answer") { shows("조각 59") }
        until("the end of the turn") { app.cores.computers.value.single().sessions.single().run { !working && waitsFor == null } }
        assertEquals("its card is gone", 0, rule.onAllNodesWithText("허용").fetchSemanticsNodes().size)
        picture("answered")

        rule.onNode(hasSetTextAction()).performTextInput("고맙습니다. 이어서 해 주세요.")
        settle()
        rule.onNodeWithContentDescription("보내기").performClick()
        val ref = app.cores.computers.value.single().sessions.single().ref
        until("the second end") { app.cores.conversation(ref).value.rows.count { it.content is dev.dkk115.coy.model.Content.TurnEnd } == 2 }
        until("nothing left to be sent") { app.outbox.all.value.isEmpty() }
        assertEquals("the message is there once", 1, rule.onAllNodesWithText("고맙습니다. 이어서 해 주세요.").fetchSemanticsNodes().size)
        picture("gone-on")

        rule.runOnUiThread { app.cores.remove("pc") }
        settle()
        assertTrue(app.cores.computers.value.isEmpty())
    }
}
