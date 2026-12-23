package dev.dkk115.coy.markdown

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class HighlightTest {
    private fun inks(code: String, language: String) = Highlight.of(code, language).map { code.substring(it.from, it.to) to it.ink }

    @Test
    fun `a line of a program`() {
        assertEquals(
            listOf("let" to Ink.Keyword, "Vec" to Ink.Type, "parse" to Ink.Function, "\"a\\\"b\"" to Ink.String, "12" to Ink.Number, "// end" to Ink.Comment),
            inks("let x: Vec = parse(\"a\\\"b\", 12); // end", "rust"),
        )
        assertEquals(listOf("'a" to Ink.String), inks("x = 'a\ny", "python"))
        assertEquals(listOf("# why" to Ink.Comment), inks("a#b # why", "sh").filter { it.second == Ink.Comment })
    }

    @Test
    fun `a diff is told by its lines`() {
        assertEquals(listOf("@@ -1 +1 @@" to Ink.Meta, "-a" to Ink.Removed, "+b" to Ink.Added), inks("@@ -1 +1 @@\n-a\n+b\n c", "diff"))
    }

    @Test
    fun `a language that is not known has no colours, and no text breaks the others`() {
        assertTrue(inks("let x", "brainfuck").isEmpty())
        val odd = listOf("", "\"", "'''", "/*", "\\", "@", "\"\\", "`", "<!--", "1.", "한글 \"가\" 나", "#", "{{}}")
        for (code in odd) {
            for (language in listOf("rust", "ts", "python", "html", "sql", "json", "ps1", "yaml")) {
                val found = Highlight.of(code, language)
                assertTrue(found.all { it.from < it.to && it.to <= code.length } && found.zipWithNext().all { (a, b) -> a.to <= b.from })
            }
        }
    }
}
