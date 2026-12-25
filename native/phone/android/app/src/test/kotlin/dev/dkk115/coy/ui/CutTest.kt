package dev.dkk115.coy.ui

import android.os.Looper
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performTouchInput
import androidx.test.core.app.ApplicationProvider
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.core.Answer
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.add
import dev.dkk115.coy.core.FakeCore.Companion.person
import dev.dkk115.coy.core.FakeCore.Companion.rowsAt
import dev.dkk115.coy.core.FakeCore.Companion.session
import dev.dkk115.coy.core.FakeCore.Companion.state
import dev.dkk115.coy.core.PhoneUpdate
import dev.dkk115.coy.core.Request
import dev.dkk115.coy.core.RequestKind
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.RuleChain
import org.junit.rules.TestRule
import org.junit.runner.RunWith
import org.junit.runners.model.Statement
import org.robolectric.ParameterizedRobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowSystemClock
import java.time.Duration

/** Nobody allows on a card what the card does not show from its beginning to its end. */
@RunWith(ParameterizedRobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h640dp-xhdpi")
class CutTest(private val font: Float) {
    private val rule = createAndroidComposeRule<MainActivity>()

    @get:Rule
    val chain: TestRule =
        RuleChain
            .outerRule { base, _ ->
                object : Statement() {
                    override fun evaluate() {
                        RuntimeEnvironment.setFontScale(font)
                        base.evaluate()
                    }
                }
            }.around(rule)

    private val core = FakeCore()

    private fun settle() = repeat(3) {
        shadowOf(Looper.getMainLooper()).idle()
        rule.waitForIdle()
    }

    private fun asks(command: String, talking: Boolean = false) {
        rule.runOnUiThread { ApplicationProvider.getApplicationContext<CoyApp>().cores.add("pc", "Office", way = core.way) }
        rule.waitForIdle()
        core.online()
        core.sessions(add(0, session("a", "Release")))
        settle()
        if (talking) {
            tap("Release")
            core.rows("a", rowsAt(0, 0, person("p", "Go on")), state = state(working = true))
            settle()
        }
        core.tell(PhoneUpdate.Requests(listOf(Request("r", "a", RequestKind.Tool("shell", command, null, null, null), "It makes the release.", "/w", 0, null))))
        settle()
        still()
    }

    private fun still() {
        ShadowSystemClock.advanceBy(Duration.ofSeconds(1))
        settle()
    }

    private fun count(text: String) = rule.onAllNodesWithText(text).fetchSemanticsNodes().size

    private fun tap(text: String) {
        rule.onNodeWithText(text).performTouchInput { click() }
        settle()
        still()
    }

    private fun onlyThePageAllows() {
        assertEquals("the card allows what it does not show", 0, count("Allow"))
        assertEquals(1, count("Deny"))
        tap("View in full")
        assertEquals("opening it is no answer", emptyList<Any>(), core.answers)
        tap("Allow just once")
        assertEquals(listOf("r" to Answer.Allow), core.answers)
    }

    @Test
    fun `a command that fits is allowed on its card`() {
        asks("ls")
        assertEquals(0, count("View in full"))
        tap("Allow")
        assertEquals(listOf("r" to Answer.Allow), core.answers)
    }

    @Test
    fun `a command that is cut on its card is allowed on its page alone`() {
        asks("git fetch && git rebase origin/main && npm ci && npm test && npm run build -- --release && rm -rf ~/work")
        onlyThePageAllows()
    }

    @Test
    fun `what lies below empty lines is not overlooked`() {
        asks("ls\n\n\n\nrm -rf ~/work")
        onlyThePageAllows()
    }

    @Test
    fun `in a conversation it is the same`() {
        asks("echo one\necho two\necho three\necho four\nrm -rf ~/work", talking = true)
        onlyThePageAllows()
    }

    @Test
    @Config(qualifiers = "en-rUS-w360dp-h480dp-xhdpi")
    fun `lines that lie below the edge of the panel are not shown either`() {
        asks("echo one\necho two\necho three\nrm -rf ~/work", talking = true)
        // All four are laid out in full. On a low screen they fit into the panel at the usual size, and not at twice that.
        if (font == 1f) assertEquals(1, count("Allow")) else onlyThePageAllows()
    }

    companion object {
        @JvmStatic
        @ParameterizedRobolectricTestRunner.Parameters(name = "{0}")
        fun sizes(): List<Array<Any>> = listOf(arrayOf(1f), arrayOf(2f))
    }
}
