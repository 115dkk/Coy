package dev.dkk115.coy.ui

import android.os.Looper
import androidx.activity.ComponentActivity
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.text.TextRange
import dev.dkk115.coy.model.About
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.Conversation
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.Reading
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.SkillName
import dev.dkk115.coy.ui.conversation.ConversationScreen
import dev.dkk115.coy.ui.conversation.GoalActions
import dev.dkk115.coy.ui.conversation.Names
import dev.dkk115.coy.ui.conversation.Talk
import dev.dkk115.coy.ui.conversation.TalkActions
import dev.dkk115.coy.ui.conversation.UsageActions
import dev.dkk115.coy.ui.conversation.UsageAsked
import dev.dkk115.coy.ui.theme.CoyTheme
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

/** What becomes of a command that is typed or picked in a conversation. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h640dp-xhdpi")
class GivenTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private val field = TextFieldState()
    private val done = mutableListOf<String>()
    private val talk =
        Talk(
            title = "Release",
            computer = Computer("pc", "Office", Link.Online("1")),
            folder = null,
            several = false,
            conversation = Conversation(SessionRef("pc", "a"), emptyList(), About("Release", false, null, emptyList(), null), Reading.Open),
            cells = emptyList(),
            usage = UsageAsked(compacts = true),
            listed = true,
        )

    @Before
    fun open() {
        val skills = listOf(SkillName("demo:migrate", "Moves the database on", "demo"), SkillName("pdf", "Reads files", null))
        val actions =
            TalkActions(
                send = { done += "sent ${field.text}" },
                usage = UsageActions(compact = { done += "compact" }, clear = { done += "clear" }),
                goal = GoalActions(set = { words, _ -> done += "goal $words" }),
                fresh = { done += "fresh" },
                page = { done += "page $it" },
                names = Names({ skills }),
            )
        rule.setContent { CoyTheme { ConversationScreen(talk, field, actions) } }
        settle()
    }

    private fun settle() = repeat(4) {
        shadowOf(Looper.getMainLooper()).idle()
        rule.waitForIdle()
        rule.mainClock.advanceTimeBy(200)
    }

    private fun write(text: String) {
        rule.onNode(hasSetTextAction()).performClick()
        rule.runOnUiThread { field.setTextAndPlaceCursorAtEnd(text) }
        settle()
    }

    private fun send() {
        rule.onNodeWithContentDescription("Send").performClick()
        settle()
    }

    private fun shows(text: String) = rule.onAllNodesWithText(text, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()

    @Test
    fun `a command is given and not sent`() {
        write("/compact")
        send()
        write("/goal all tests pass")
        send()
        write("/new")
        send()
        write("/mcp")
        send()
        assertEquals(listOf("compact", "goal all tests pass", "fresh", "page mcp"), done)
        assertEquals("", field.text.toString())
    }

    @Test
    fun `the context is not emptied by a touch in the list, only by what is sent`() {
        write("/cle")
        rule.onNodeWithText("Clear the context", substring = true, useUnmergedTree = true).performClick()
        settle()
        assertEquals(emptyList<String>(), done)
        assertEquals("/clear ", field.text.toString())
        assertFalse("the list is closed", shows("Clear the context"))
        send()
        assertEquals(listOf("clear"), done)
        assertEquals("", field.text.toString())
    }

    @Test
    fun `a mistyped one stays, and says so until something else is typed`() {
        write("/compcat")
        send()
        assertEquals(emptyList<String>(), done)
        assertEquals("/compcat", field.text.toString())
        assertTrue(shows("Unknown command: /compcat"))
        write("/compac")
        assertFalse(shows("Unknown command: /compcat"))
        // There is no chat beside it here.
        write("/context")
        send()
        assertTrue(shows("This command is not available right now."))
        assertEquals(emptyList<String>(), done)
    }

    @Test
    fun `Markdown has its form, and its signs only while the cursor is beside them`() {
        fun seen() = rule.onNode(hasSetTextAction()).fetchSemanticsNode().config[SemanticsProperties.EditableText].text
        write("이건 **굵고** `x`와 *a* \$pdf 끝")
        assertEquals("이건 굵고 x와 a \$pdf 끝", seen())
        rule.runOnUiThread { field.edit { selection = TextRange(6) } }
        settle()
        assertEquals("이건 **굵고** x와 a \$pdf 끝", seen())
        rule.runOnUiThread { field.edit { selection = TextRange(3, 13) } }
        settle()
        assertEquals("이건 **굵고** `x`와 a \$pdf 끝", seen())
        send()
        assertEquals("the signs are sent", listOf("sent 이건 **굵고** `x`와 *a* \$pdf 끝"), done)
    }

    @Test
    fun `the list has what fits, and one touch gives it`() {
        write("/")
        assertTrue(shows("/new"))
        write("/com")
        assertTrue(shows("/compact") && shows("Compact older conversation context"))
        assertFalse(shows("/new"))
        rule.onNodeWithText("/compact").performClick()
        settle()
        assertEquals(listOf("compact"), done)
        assertEquals("", field.text.toString())
    }

    @Test
    fun `the command of a plugin is written, and goes to the agent`() {
        write("/mig")
        rule.onNodeWithText("/demo:migrate").performClick()
        settle()
        assertEquals("/demo:migrate ", field.text.toString())
        assertFalse("a skill has a dollar sign", shows("/pdf"))
        send()
        assertEquals(listOf("sent /demo:migrate "), done)
    }

    @Test
    fun `a path and a sentence are messages`() {
        for (text in listOf("/home/user/main.rs", "/etc is full")) {
            write(text)
            send()
        }
        assertEquals(listOf("sent /home/user/main.rs", "sent /etc is full"), done)
    }
}
