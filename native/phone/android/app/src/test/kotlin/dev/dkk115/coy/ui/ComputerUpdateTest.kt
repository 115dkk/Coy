package dev.dkk115.coy.ui

import android.os.Looper
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import dev.dkk115.coy.model.ComputerUpdate
import dev.dkk115.coy.model.ComputerUpdate.Act
import dev.dkk115.coy.model.ComputerUpdate.Stand
import dev.dkk115.coy.model.ComputerUpdate.Trouble
import dev.dkk115.coy.model.ComputerUpdate.WaitsFor
import dev.dkk115.coy.ui.settings.ComputerUpdateGroup
import dev.dkk115.coy.ui.settings.ComputerUpdating
import dev.dkk115.coy.ui.theme.CoyTheme
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** The versions of the Coy on a computer, as its page on the phone shows them (docs/adr/0058). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w411dp-h891dp-xhdpi")
class ComputerUpdateTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private var updating by mutableStateOf(ComputerUpdating(offered))
    private val acts = ArrayList<Act>()

    private fun shows(first: ComputerUpdating) {
        updating = first
        rule.setContent { CoyTheme { Column { ComputerUpdateGroup(updating) { acts += it } } } }
        settle()
    }

    private fun tell(next: ComputerUpdating) {
        rule.runOnUiThread { updating = next }
        settle()
    }

    private fun settle() = repeat(3) {
        shadowOf(Looper.getMainLooper()).idle()
        rule.waitForIdle()
    }

    private fun there(text: String, within: Boolean = false) = rule.onAllNodesWithText(text, substring = within).fetchSemanticsNodes().isNotEmpty()

    private fun press(text: String) {
        rule.onNodeWithText(text).performClick()
        settle()
    }

    @Test
    fun `one press has it downloaded and restarted, and each step says what comes`() {
        shows(ComputerUpdating(offered))
        assertTrue(there("New version 0.26.0"))
        press("Update")
        tell(ComputerUpdating(offered.copy(stand = Stand.Downloading, percent = 43, restarts = true, acts = setOf(Act.Stop))))
        assertTrue(there("Downloaded 43%"))
        press("Stop")
        val waits = offered.copy(stand = Stand.Ready, restarts = true, waitsFor = WaitsFor.Tasks, tasks = 2, acts = setOf(Act.Stop, Act.RestartNow))
        tell(ComputerUpdating(waits))
        assertTrue(there("The restart comes when the running tasks are done."))
        press("Cancel")
        // The connection goes with the restart, and that is as it should be.
        tell(ComputerUpdating(waits.copy(waitsFor = null, tasks = 0), away = true, restarting = true))
        assertTrue(there("Coy on the computer is restarting"))
        assertTrue(!there("Cancel"))
        tell(ComputerUpdating(ComputerUpdate("0.26.0", Stand.Newest, acts = setOf(Act.Check)), "12:42"))
        assertTrue(there("This is the newest version.", within = true))
        assertEquals(listOf(Act.Update, Act.Stop, Act.Stop), acts)
    }

    @Test
    fun `nothing is stopped without a question that counts it`() {
        shows(
            ComputerUpdating(
                offered.copy(stand = Stand.Ready, restarts = true, waitsFor = WaitsFor.Tasks, tasks = 2, commands = 1, acts = setOf(Act.RestartNow)),
            ),
        )
        press("Restart now")
        assertTrue(there("2 tasks are running and will be stopped. 1 background command is running and will be stopped."))
        press("Cancel")
        assertEquals(emptyList<Act>(), acts)
        press("Restart now")
        press("Restart")
        assertEquals(listOf(Act.RestartNow), acts)
        assertTrue("the question is answered", !there("Restart"))
        // What was asked about has ended meanwhile, and the next task does not bring the question back.
        val waits = updating
        press("Restart now")
        tell(ComputerUpdating(offered.copy(stand = Stand.Ready, restarts = true)))
        assertTrue(!there("Restart"))
        tell(waits)
        assertTrue(there("Restart now") && !there("Restart"))
    }

    @Test
    fun `what the phone cannot do is said, and offers no button`() {
        shows(ComputerUpdating(offered.copy(stand = Stand.NeedsRights, acts = emptySet())))
        for ((stand, words) in listOf(
            Stand.NeedsRights to "Installing it needs an administrator at the computer. Open Settings, About in Coy there.",
            Stand.ByHand to "This version cannot be installed from the phone. On the computer, see Settings, About in Coy.",
        )) {
            tell(ComputerUpdating(offered.copy(stand = stand, acts = emptySet())))
            assertTrue("$stand", there(words) && !there("Update") && !there("Restart"))
        }
        tell(ComputerUpdating(offered.copy(trouble = Trouble.NoRoom)))
        assertTrue(there("The computer has too little free space. Free some, then try again.") && there("Update"))
        tell(ComputerUpdating(ComputerUpdate("0.25.0", Stand.NoRelease)))
        assertTrue(!there("Updates"))
        // A stand that a newer computer has and this app does not know.
        tell(ComputerUpdating(ComputerUpdate("0.25.0", Stand.Unknown)))
        assertTrue(!there("Updates"))
    }

    private companion object {
        val offered = ComputerUpdate("0.25.0", Stand.Offered, "0.26.0", acts = setOf(Act.Update, Act.Check))
    }
}
