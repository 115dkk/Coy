package dev.dkk115.coy.ui

import android.os.Looper
import androidx.activity.ComponentActivity
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.unit.Density
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import dev.dkk115.coy.model.About
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.Conversation
import dev.dkk115.coy.model.HowFar
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.Progress
import dev.dkk115.coy.model.Progress.Pace
import dev.dkk115.coy.model.Reading
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.Step
import dev.dkk115.coy.model.StepGroup
import dev.dkk115.coy.ui.conversation.ConversationScreen
import dev.dkk115.coy.ui.conversation.Talk
import dev.dkk115.coy.ui.conversation.TalkActions
import dev.dkk115.coy.ui.parts.lightOf
import dev.dkk115.coy.ui.theme.CoyTheme
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** The line over the field and the list that it opens, while the steps change under the eyes of whoever looks at them. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h640dp-xhdpi")
class ProgressTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private val names = List(30) { "Step number $it" }
    private var talk by mutableStateOf(talk(progress(2)))
    private var font = 1f

    private fun step(at: Int, state: Step.State) = Step(names[at], names[at], null, state)

    /** So many of thirty are done, and the next one is in hand. */
    private fun progress(done: Int, pace: Pace = if (done == 30) Pace.Finished else Pace.GoesOn, words: String? = names.getOrNull(done)) = Progress(
        HowFar(done, 30, words),
        pace,
        listOf(StepGroup(StepGroup.Heading.None, names.indices.drop(done).map { step(it, if (it == done) Step.State.InHand else Step.State.Open) }))
            .filter { it.steps.isNotEmpty() },
        done = (0 until done).map { step(it, Step.State.Done) },
    )

    private fun talk(progress: Progress?) = Talk(
        title = "Release",
        computer = Computer("pc", "Office", Link.Online("1")),
        folder = null,
        several = false,
        conversation =
            Conversation(
                SessionRef("pc", "a"),
                emptyList(),
                About("Release", progress?.pace == Pace.GoesOn, null, emptyList(), null, progress = progress),
                Reading.Open,
            ),
        cells = emptyList(),
        outgoing = emptyList(),
    )

    private fun settle() = repeat(3) {
        shadowOf(Looper.getMainLooper()).idle()
        rule.waitForIdle()
    }

    private fun tell(progress: Progress?) {
        rule.runOnUiThread { talk = talk(progress) }
        settle()
    }

    private fun open() {
        val field = TextFieldState()
        rule.setContent {
            CompositionLocalProvider(LocalDensity provides Density(LocalDensity.current.density, font)) {
                CoyTheme { ConversationScreen(talk, field, TalkActions()) }
            }
        }
        settle()
    }

    private val line = SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button) and hasText("Steps done: ", substring = true)

    private fun said() = rule.onNode(line).fetchSemanticsNode().config.let { it.getOrNull(SemanticsProperties.Text)?.joinToString() }

    private fun fieldTop() = rule.onNode(hasSetTextAction()).fetchSemanticsNode().boundsInRoot.top

    /** The keyboard comes, so high, or goes. */
    private fun keys(high: Int) {
        val told = WindowInsetsCompat.Builder().setInsets(WindowInsetsCompat.Type.ime(), Insets.of(0, 0, 0, high)).build()
        rule.runOnUiThread { ViewCompat.dispatchApplyWindowInsets(rule.activity.window.decorView, told) }
        settle()
    }

    @Test
    fun `the line is one phrase, and says nothing by itself`() {
        open()
        assertEquals("Steps done: 2 of 30, Step number 2", said())
        val node = rule.onNode(line).fetchSemanticsNode()
        assertNull(node.config.getOrNull(SemanticsProperties.LiveRegion))
        assertNull("nothing is said in place of it", node.config.getOrNull(SemanticsProperties.ContentDescription))
        assertEquals("Show more", node.config[SemanticsActions.OnClick].label)
        tell(progress(2, Pace.Stopped))
        assertEquals("Steps done: 2 of 30, Stopped, Step number 2", said())
        tell(progress(30))
        assertEquals("Steps done: 30 of 30, All steps done", said())
        tell(null)
        rule.onNode(line).assertDoesNotExist()
    }

    @Test
    fun `nothing round the line moves while the steps change`() = stands()

    @Test
    fun `nor at a large text, where a long step takes a second line`() {
        font = 2f
        stands()
    }

    private fun stands() {
        open()
        for (high in listOf(0, 520)) {
            keys(high)
            val top = fieldTop()
            val line = rule.onNode(line).fetchSemanticsNode().boundsInRoot
            assertTrue("the field is in sight", line.bottom <= top && top < rule.activity.window.decorView.height - high)
            val long = "A step whose words are so many that they never find room on one line of a phone"
            val changes = listOf(progress(3), progress(12), progress(12, words = long), progress(12, words = null))
            for (next in changes + Pace.entries.map { progress(12, it, long) } + progress(30)) {
                tell(next)
                assertEquals("$high, ${next.pace}, ${next.far}", top to line, fieldTop() to rule.onNode(this.line).fetchSemanticsNode().boundsInRoot)
            }
            tell(progress(2))
        }
    }

    private val scroller = SemanticsMatcher.keyIsDefined(SemanticsActions.ScrollBy) and hasAnyAncestor(isDialog())

    private fun scrolled() = rule.onNode(scroller).fetchSemanticsNode().config[SemanticsProperties.VerticalScrollAxisRange].value()

    private fun top(words: String) = rule.onNode(hasText(words) and hasAnyAncestor(isDialog())).fetchSemanticsNode().positionInRoot.y

    @Test
    fun `the list stays where the person has scrolled it to, and each step where it stood`() {
        open()
        rule.onNode(line).performClick()
        settle()
        rule.onNode(scroller).performSemanticsAction(SemanticsActions.ScrollBy) { val _ = it(0f, 300f) }
        settle()
        val (at, place) = scrolled() to top(names[12])
        assertTrue("$at", at > 0)
        tell(progress(9))
        assertEquals(at, scrolled())
        assertEquals("seven steps above it are done meanwhile", place, top(names[12]))
        tell(progress(30))
        assertEquals(at to place, scrolled() to top(names[12]))
        rule.onNode(hasText(names[12]) and hasAnyAncestor(isDialog())).assertIsDisplayed()
    }

    @Test
    fun `the list has headings, and goes with the steps`() {
        open()
        rule.onNode(line).performClick()
        settle()
        val heading = SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading) and hasAnyAncestor(isDialog())
        assertEquals(1, rule.onAllNodes(heading).fetchSemanticsNodes().size)
        rule.onNodeWithText("Steps done: 2").assertExists()
        rule.onNode(hasText(names[1]) and hasAnyAncestor(isDialog())).assertDoesNotExist()
        tell(null)
        tell(progress(1))
        rule.onNode(isDialog()).assertDoesNotExist()
    }

    /** What the light covers can be told from what is done, and it goes on over the top of the ring. */
    @Test
    fun `the light of the ring lies on what is left alone`() {
        assertTrue(lightOf(part = 0.5f, head = 0.6f).all { (from, to, _) -> from >= 0.5f && to <= 1f && from < to })
        assertEquals("it is under what is done", emptyList<Any>(), lightOf(part = 0.5f, head = 0.3f))
        val across = lightOf(part = 0f, head = 0.1f)
        assertTrue(across.any { it.second > 0.95f } && across.any { it.first < 0.05f })
        assertTrue("its head is the brightest", across.maxBy { it.third }.second <= 0.11f)
        assertEquals(emptyList<Any>(), lightOf(part = 1f, head = 0.4f))
    }
}
