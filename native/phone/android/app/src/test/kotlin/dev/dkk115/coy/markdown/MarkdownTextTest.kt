package dev.dkk115.coy.markdown

import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Test
import kotlin.random.Random

class MarkdownTextTest {
    private fun read(text: String) = MarkdownText().read(text)

    private fun words(text: String) = Block.Paragraph(Words(text))

    @Test
    fun `the parts that a reply is made of`() {
        val blocks =
            read(
                """
                # Title

                A **bold** word, `code` and [a link](https://example.com).

                1. one
                2. two
                   - inner

                > said

                ```Kotlin title="x"
                val a = 1
                ```

                | A | B |
                | --- | ---: |
                | 1 | 2 |

                - [x] done

                ---
                """.trimIndent(),
            )
        val expected =
            listOf(
                Block.Heading(1, Words("Title")),
                Block.Paragraph(
                    Words(
                        "A bold word, code and a link.",
                        listOf(
                            Span(2, 6, Span.Style.Strong),
                            Span(13, 17, Span.Style.Code),
                            Span(22, 28, Span.Style.Link("https://example.com")),
                        ),
                    ),
                ),
                Block.Entry(Mark.Number(1), listOf(words("one")), close = false),
                Block.Entry(Mark.Number(2), listOf(words("two"), Block.Entry(Mark.Bullet, listOf(words("inner")), close = false)), close = true),
                Block.Quote(listOf(words("said"))),
                Block.Code("kotlin", "val a = 1"),
                Block.Table(listOf(Words("A"), Words("B")), listOf(listOf(Words("1"), Words("2"))), listOf(Side.Start, Side.End)),
                Block.Entry(Mark.Task(true), listOf(words("done")), close = false),
                Block.Rule,
            )
        assertEquals(expected, blocks)
    }

    @Test
    fun `an address that a phone cannot open is no link`() {
        assertEquals(listOf(words("see main.rs")), read("see [main.rs](/home/me/main.rs:12)"))
        assertEquals(listOf(words("do")), read("[do](javascript:alert)"))
        assertEquals(1, (read("https://example.com/a").single() as Block.Paragraph).words.spans.size)
    }

    @Test
    fun `in what comes from a computer a path is a link, and only what can be one`() {
        fun links(text: String) =
            (MarkdownText(files = true).read(text).single() as Block.Paragraph).words.spans.mapNotNull { (it.style as? Span.Style.Link)?.url }
        for (path in listOf("/home/me/main.rs:12", "src/a.rs#L3", "../a.md", "C:/a.rs:4", "a.rs:12:3", "Makefile:7", "file:///w/a.md", "https://a.b/c")) {
            assertEquals(listOf(path), links("[x](<$path>)"))
        }
        for (other in listOf("#part", "?a", "//host/x", "javascript:alert", "tel:123", "content://a/b.docx", "android.resource://a/1")) {
            assertEquals(other, emptyList<String>(), links("[x](<$other>)"))
        }
        assertEquals(
            "one without a description has its name",
            "flow.png",
            (MarkdownText(files = true).read("![](art/flow.png)").single() as Block.Paragraph).words.text,
        )
        assertEquals(listOf("report.docx"), links("See [`report.docx`](<report.docx>)."))
    }

    @Test
    fun `HTML is shown as it is written, but for its comments and breaks`() {
        assertEquals(listOf(words("<div>x</div>")), read("<div>x</div>"))
        assertEquals(emptyList<Block>(), read("<!-- x -->"))
        assertEquals(listOf(words("a\nb")), read("a<br>b"))
    }

    @Test
    fun `a text that grows is read as the whole of it is, however it is cut`() {
        val random = Random(3)
        repeat(400) { round ->
            val text = List(random.nextInt(1, 9)) { PIECES[random.nextInt(PIECES.size)] }.joinToString("")
            val growing = MarkdownText()
            var at = 0
            while (at < text.length) {
                at = (at + random.nextInt(1, 12)).coerceAtMost(text.length)
                assertEquals("round $round of $at in:\n$text", read(text.substring(0, at)), growing.read(text.substring(0, at)))
            }
        }
    }

    @Test
    fun `what was read stays the same object`() {
        val text = MarkdownText()
        val before = text.read("one\n\ntwo\n\nthree\n\nfour", growing = true)
        val after = text.read("one\n\ntwo\n\nthree\n\nfour and more", growing = true)
        assertSame(before[0], after[0])
        assertSame(before[1], after[1])
        assertEquals(words("four and more"), after[3])
    }

    @Test
    fun `a text that is another one is read anew`() {
        val text = MarkdownText()
        text.read("one\n\ntwo\n\nthree")
        assertEquals(read("One\n\ntwo"), text.read("One\n\ntwo"))
    }

    @Test
    fun `marks that are not closed yet do not flash up`() {
        fun growing(text: String) = MarkdownText().read(text, growing = true)
        val bold = Block.Paragraph(Words("a bo", listOf(Span(2, 4, Span.Style.Strong))))
        assertEquals(listOf(bold), growing("a **bo"))
        assertEquals(listOf(bold), growing("a **bo*"))
        assertEquals(listOf(words("a")), growing("a **"))
        assertEquals(listOf(words("a")), growing("a `"))
        assertEquals(listOf(Block.Paragraph(Words("a co", listOf(Span(2, 4, Span.Style.Code))))), growing("a `co"))
        assertEquals("not within code", listOf(Block.Code("", "a ** b")), growing("```\na ** b"))
        assertEquals("the whole text is taken as it is", listOf(words("a **bo")), read("a **bo"))
    }

    private companion object {
        val PIECES =
            listOf(
                "A paragraph with **bold** and `code`.\n\n",
                "A line\nand another\n",
                "- one\n- two\n\n",
                "1. first\n2. second\n\n",
                "3. third\n",
                "  indented\n\n",
                "    deeper\n",
                "> quote\n",
                "> - in a quote\n\n",
                "```kotlin\nval a = \"b\"\n\nfun c()\n```\n\n",
                "~~~\nx\n",
                "| a | b |\n| --- | --- |\n| 1 | 2 |\n\n",
                "# Heading\n",
                "text\n---\n",
                "***\n\n",
                "<div>\nhtml\n</div>\n\n",
                "\n",
                "[link](https://a.b/c) https://example.com\n",
                "- [ ] open\n- [x] done\n",
                "\tcode by tab\n\n",
                "2",
                ". x\n",
                "\n\n",
                "가나다 **라마** 바사\n\n",
            )
    }
}
