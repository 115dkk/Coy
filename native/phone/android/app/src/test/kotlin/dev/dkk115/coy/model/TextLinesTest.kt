package dev.dkk115.coy.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.random.Random

class TextLinesTest {
    private fun whole(text: String, name: String = "a.rs") = TextLines(name).add(text)

    @Test
    fun `a text has its lines, whatever they end with`() {
        assertEquals(listOf(LinePiece(1, true, "one"), LinePiece(2, true, ""), LinePiece(3, true, "three")), whole("one\r\n\nthree\n"))
        assertEquals("the last line is not closed", listOf("a", "b"), whole("a\nb").map { it.text })
        assertEquals(emptyList<LinePiece>(), whole(""))
        assertEquals("what is deeper is seen to be", "        x", whole("\t\tx")[0].text)
    }

    @Test
    fun `however a text is cut on its way, it has the same lines and the same colours`() {
        val random = Random(5)
        val text = "fn main() {\r\n\tlet a = \"b\"; // 1\n}\n\n" + "let long = 12; ".repeat(200) + "\n\uD83D\uDE00 end"
        repeat(60) { round ->
            val lines = TextLines("a.rs")
            var at = 0
            while (at < text.length) {
                val to = (at + random.nextInt(1, 900)).coerceAtMost(text.length)
                lines.add(text.substring(at, to))
                at = to
            }
            assertEquals("round $round", whole(text), lines.pieces)
            assertEquals("as it is in the file", text, lines.text)
        }
    }

    @Test
    fun `a line of a megabyte comes in pieces that fit on a screen, and no letter is cut in two`() {
        val line = "\uD83D\uDE00".repeat(300_000)
        val pieces = whole("first\n$line\nlast")
        assertTrue(pieces.all { it.text.length <= 1_000 && !it.text.last().isHighSurrogate() })
        assertEquals(line, pieces.filter { it.number == 2 }.joinToString("") { it.text })
        assertEquals("only the first piece has the number", 1, pieces.count { it.number == 2 && it.starts })
        assertEquals(LinePiece(3, true, "last"), pieces.last())
        assertEquals(1, pieces.indexOfLine(2))
        assertEquals(pieces.lastIndex, pieces.indexOfLine(3))
        assertEquals("the text is shorter than the one who named the line thought", pieces.lastIndex, pieces.indexOfLine(900))
    }

    @Test
    fun `a colour that goes over several pieces is in each of them`() {
        val pieces = whole("/* " + "x".repeat(1_500) + "\nend */ let a")
        assertEquals(listOf(1, 1, 2), pieces.map { it.number })
        assertEquals(listOf(0 to 1_000, 0 to 503, 0 to 6), pieces.map { piece -> piece.inks.first().let { it.from to it.to } })
        assertEquals("the word after it has its own", 2, pieces.last().inks.size)
    }

    @Test
    fun `a link in a file is meant from the folder of that file`() {
        fun from(path: String, folder: String) = FileAt(path, 3).from(folder)
        assertEquals(FileAt("/w/app/docs/../src/a.rs", 3), from("../src/a.rs", "/w/app/docs"))
        assertEquals(FileAt("D:\\work/a.md", 3), from("a.md", "D:\\work\\"))
        for (whole in listOf("/etc/a", "C:\\a.rs", "c:/a.rs", "\\\\host\\a", "~/a")) assertEquals(FileAt(whole, 3), from(whole, "/w"))
    }

    @Test
    fun `a file that a change has taken away is not there, until that is undone`() {
        fun there(became: Became, undone: Boolean = false) = ChangedFile("a", null, became, 0, 0, undone = undone).isThere
        assertEquals(listOf(true, true, false), listOf(Became.Changed, Became.Added, Became.Deleted).map { there(it) })
        assertEquals(listOf(true, false, true), listOf(Became.Changed, Became.Added, Became.Deleted).map { there(it, undone = true) })
    }
}
