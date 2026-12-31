package dev.dkk115.coy.ui

import dev.dkk115.coy.ui.conversation.Command
import dev.dkk115.coy.ui.conversation.Given
import dev.dkk115.coy.ui.conversation.commandIn
import dev.dkk115.coy.ui.conversation.marksIn
import dev.dkk115.coy.ui.conversation.slashIn
import dev.dkk115.coy.ui.conversation.that
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class CommandsTest {
    /** The cases of the desktop (`commands.rs`). */
    @Test
    fun `a line of one word after a slash is a command`() {
        assertEquals(Given.Known(Command.Compact), commandIn("/compact"))
        assertEquals(Given.Known(Command.New), commandIn(" /New \n"))
        assertEquals("it is no new conversation", Given.Known(Command.Clear), commandIn("/clear "))
        assertEquals(Given.Known(Command.Settings), commandIn("/config"))
        assertEquals("a mistyped one does not go to the model", Given.Unknown("compcat"), commandIn("/compcat"))
        assertEquals(Given.Known(Command.Goal, "all tests pass"), commandIn("/goal all tests pass"))
        assertEquals(Given.Known(Command.Side, "why?"), commandIn("/btw why?"))
        for (message in listOf("/", "compact", "/home/user/main.rs", "/etc is full", "/compact now", "a /compact", "")) {
            assertNull(message, commandIn(message))
        }
        for (ofAPlugin in listOf("/demo:db:migrate", "/demo:db:migrate main")) assertNull(ofAPlugin, commandIn(ofAPlugin))
    }

    @Test
    fun `the list follows the word until a space ends it`() {
        assertEquals(listOf("", "comp", "demo:db"), listOf("/", " /comp", "/demo:db").map(::slashIn))
        for (other in listOf("", "comp", "/compact ", "/home/user", "/etc is", "a /b")) assertNull(other, slashIn(other))
        assertEquals(listOf(Command.Compact, Command.Context, Command.Settings), Command.entries.toList().that("CO"))
        assertEquals(Command.entries.toList(), Command.entries.toList().that(""))
    }

    @Test
    fun `every command has a name that the desktop knows`() {
        val desktop = File("../../../desktop/crates/coy-desktop/src/commands.rs").readText()
        for (name in Command.entries.flatMap { it.names }) assertTrue(name, "\"$name\"" in desktop)
        val names = Command.entries.flatMap { it.names }
        assertEquals(names.distinct(), names)
    }

    @Test
    fun `what means something is marked, and nothing else`() {
        val skills = setOf("review", "demo:db:migrate")
        fun marked(text: String, own: Boolean = true) = marksIn(text, skills, own).map { text.substring(it) }
        assertEquals(listOf("/compact"), marked(" /compact"))
        assertEquals(listOf("/goal"), marked("/goal all tests pass"))
        assertEquals("it was sent as a message", emptyList<String>(), marked("/compact", own = false))
        assertEquals(emptyList<String>(), marked("/compcat"))
        assertEquals(listOf("/demo:db:migrate"), marked("/demo:db:migrate main", own = false))
        assertEquals(emptyList<String>(), marked("/demo:db:drop"))
        assertEquals(listOf("\$review", "\$demo:db:migrate"), marked("Take \$review: then \$demo:db:migrate..."))
        assertEquals("a particle ends a name", listOf("\$review"), marked("이걸 \$review로 봐 줘"))
        assertEquals("a variable of a shell", emptyList<String>(), marked("`\$review` \$review_env"))
        assertEquals(listOf("\$review"), marked("(\$review) \$HOME \$5 a\$review \$reviews"))
    }
}
