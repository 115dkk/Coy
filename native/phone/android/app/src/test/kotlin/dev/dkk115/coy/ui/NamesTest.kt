package dev.dkk115.coy.ui

import android.app.Application
import android.os.Looper
import androidx.activity.ComponentActivity
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.text.TextRange
import dev.dkk115.coy.core.Refusal
import dev.dkk115.coy.core.RefusedException
import dev.dkk115.coy.model.SkillName
import dev.dkk115.coy.ui.conversation.Adding
import dev.dkk115.coy.ui.conversation.Composer
import dev.dkk115.coy.ui.conversation.FieldFiles
import dev.dkk115.coy.ui.conversation.Names
import dev.dkk115.coy.ui.conversation.pathWritten
import dev.dkk115.coy.ui.conversation.signAt
import dev.dkk115.coy.ui.theme.CoyTheme
import kotlinx.coroutines.CompletableDeferred
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** Skills and files of the project that a message names. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h640dp-xhdpi", application = Application::class)
class NamesTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private val field = TextFieldState()
    private val asked = ArrayList<String>()
    private var onSkills: suspend () -> List<SkillName> = {
        listOf(SkillName("pdf", "Read a PDF", null), SkillName("docs:pdf-read", "", "docs"), SkillName("tidy", "", null))
    }
    private var onFiles: suspend (String) -> List<String> = { listOf("src/", "docs/설계 문서.md") }
    private val add = Adding()
    private var names by mutableStateOf<Names?>(Names({ onSkills() }, ::files))

    private suspend fun files(words: String): List<String> {
        asked += words
        return onFiles(words)
    }

    /** The sign at the `|` in the text, and what is typed after it. */
    private fun typed(text: String): Pair<Char, String>? {
        val cursor = text.indexOf('|')
        val all = text.replace("|", "")
        val sign = signAt(all, TextRange(cursor)) ?: return null
        assertEquals(cursor, sign.to)
        return all[sign.from] to sign.words
    }

    @Test
    fun `a sign begins a name where a word begins`() {
        for (
        (text, name) in
        listOf(
            "@|" to "",
            "고쳐 줘 @설계|" to "설계",
            "(@src/ma|in.rs)" to "src/ma",
            "줄 하나\n@a|" to "a",
            "@icon@2x|" to "icon@2x",
            "see @\"설계 문|" to "설계 문",
            "\"@a|" to "a",
            "@\"say \\\"hi|" to "say \"hi",
        )
        ) {
            assertEquals(text, '@' to name, typed(text))
        }
        for ((text, name) in listOf("$|" to "", "$|100" to "", "use \$pdf|" to "pdf", "\$docs:re|ad" to "docs:re", "```\nls\n```\n\$pd|" to "pd")) {
            assertEquals(text, '$' to name, typed(text))
        }
        val none = listOf("a@b|", "@a b|", "@\"a b\" c|", "@a\n|", "x\$pdf|", "\$HOME|", "\$100|", "`echo \$pdf|", "```\necho \$pdf|", "|@a", "plain|")
        for (text in none) assertNull(text, typed(text))
        assertNull("something is selected", signAt("@abc", TextRange(1, 3)))
    }

    @Test
    fun `a path that would not be read back whole is written in quotes`() {
        assertEquals("@src/main.rs", pathWritten("src/main.rs"))
        assertEquals("@src/", pathWritten("src/"))
        assertEquals("@\"docs/설계 문서.md\"", pathWritten("docs/설계 문서.md"))
        assertEquals("@\"say \\\"hi\\\"\"", pathWritten("say \"hi\""))
        assertEquals("@\"notes.\"", pathWritten("notes."))
    }

    private fun open() {
        rule.runOnUiThread { rule.activity.enableEdgeToEdge() }
        rule.setContent {
            CoyTheme {
                Box(Modifier.fillMaxSize(), Alignment.BottomCenter) {
                    Composer(field, "Message", FieldFiles(emptyList(), true, "", {}, null, add), {}, names = names)
                }
            }
        }
        settle()
    }

    private fun settle() = repeat(4) {
        shadowOf(Looper.getMainLooper()).idle()
        rule.waitForIdle()
        rule.mainClock.advanceTimeBy(200)
    }

    private fun write(text: String) {
        rule.runOnUiThread { field.setTextAndPlaceCursorAtEnd(text) }
        settle()
    }

    private fun shows(text: String) = rule.onAllNodesWithText(text, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()

    private fun press(text: String) {
        rule.onNodeWithText(text).performClick()
        settle()
    }

    private fun begin() {
        open()
        rule.onNode(hasSetTextAction()).performClick()
        settle()
    }

    @Test
    fun `a file that is picked stands in place of what was typed`() {
        begin()
        write("Read @des now")
        rule.runOnUiThread { field.edit { placeCursorBeforeCharAt("Read @des".length) } }
        settle()
        assertTrue("the file and where it is", shows("설계 문서.md") && shows("docs") && shows("src"))
        press("설계 문서.md")
        assertEquals("Read @\"docs/설계 문서.md\" now", field.text.toString())
        assertEquals("behind the space that was there", TextRange("Read @\"docs/설계 문서.md\" ".length), field.selection)
        assertFalse(shows("설계 문서.md"))
        rule.onNode(hasSetTextAction()).assertIsFocused()
    }

    @Test
    fun `skills that begin with it come first, and a space follows the name`() {
        begin()
        write("$")
        assertTrue(shows("tidy") && shows("Read a PDF"))
        write("\$PDF")
        assertFalse("a skill has no such letters", shows("pdf"))
        write("\$pd")
        assertTrue(shows("docs:pdf-read") && !shows("tidy"))
        press("pdf")
        assertEquals("\$pdf ", field.text.toString())
        write("\$nothing")
        assertTrue(shows("No matching skills."))
    }

    @Test
    fun `the way to them is among what is added to a message`() {
        open()
        write("Look at")
        rule.runOnUiThread { add.open = true }
        settle()
        press("Project files")
        assertEquals("Look at @", field.text.toString())
        assertFalse(add.open)
        rule.onNode(hasSetTextAction()).assertIsFocused()
        assertTrue(shows("src"))
        assertEquals(listOf(""), asked)
    }

    @Test
    fun `a slow answer says so, and what cannot be searched is not called missing`() {
        val answer = CompletableDeferred<List<String>>()
        onFiles = { answer.await() }
        begin()
        write("@a")
        assertTrue(shows("Searching project files…"))
        answer.complete(emptyList())
        settle()
        assertTrue(shows("No matching files."))
        onFiles = { throw RefusedException(Refusal.Refused, "no") }
        write("@ab")
        assertTrue(shows("Search failed."))
    }

    @Test
    fun `without a project there are no files, and without the computer no names`() {
        rule.runOnUiThread { names = Names({ onSkills() }) }
        begin()
        write("@a")
        assertFalse(shows("src"))
        assertTrue(asked.isEmpty())
        rule.runOnUiThread { add.open = true }
        settle()
        assertTrue(shows("Skills") && !shows("Project files"))
        rule.runOnUiThread {
            add.open = false
            names = null
        }
        write("$")
        assertFalse(shows("tidy"))
    }

    @Test
    fun `nothing is offered for a draft that nobody writes on`() {
        open()
        write("@a")
        assertTrue(asked.isEmpty())
        rule.onNodeWithContentDescription("Message").performClick()
        settle()
        assertEquals(listOf("a"), asked)
    }
}
