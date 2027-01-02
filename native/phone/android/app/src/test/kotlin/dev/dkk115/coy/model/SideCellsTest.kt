package dev.dkk115.coy.model

import dev.dkk115.coy.markdown.Block
import dev.dkk115.coy.markdown.Span
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class SideCellsTest {
    private fun exchange(id: String, answer: String, state: SideState = SideState.Done) = SideExchange(id, "$id?", 1, answer, state, null, "Moon")

    @Test
    fun `an answer that grows leaves alone what was read before`() {
        val cells = SideCells()
        val one = exchange("one", "First.\n\nSecond.")
        val before = cells.of(SideChat(listOf(one, exchange("two", "A.\n\nB.\n\nC.\n\nD", SideState.Running))))
        assertEquals(before.size, before.distinctBy { it.key }.size)
        val after = cells.of(SideChat(listOf(one, exchange("two", "A.\n\nB.\n\nC.\n\nD and more", SideState.Running))))
        assertEquals(before.map { it.key }, after.map { it.key })
        before.indices.take(4).forEach { assertSame("${before[it]}", before[it], after[it]) }
        val prose = after.filterIsInstance<SideCell.Prose>()
        assertSame("the first block of the one that grows", before.filterIsInstance<SideCell.Prose>()[2], prose[2])
        assertEquals(listOf(true, false, true, false, false, false), prose.map { it.starts })
    }

    @Test
    fun `a question on its way stands behind the others, and its end says that nothing has come yet`() {
        val cells = SideCells().of(SideChat(listOf(exchange("one", "First.")), sending = " why? "))
        assertEquals("why?", (cells[cells.size - 2] as SideCell.Question).words)
        val end = cells.last() as SideCell.End
        assertEquals(SideState.Running, end.exchange.state)
        assertFalse(end.answered)
        assertTrue((cells[2] as SideCell.End).answered)
    }

    @Test
    fun `what is shown has links, and what is copied has not`() {
        val cells = SideCells().of(SideChat(listOf(exchange("one", "See `a.pdf`").copy(linked = "See [`a.pdf`](<a.pdf>)"))))
        val words = ((cells[1] as SideCell.Prose).block as Block.Paragraph).words
        assertEquals("See a.pdf", words.text)
        assertTrue(words.spans.any { it.style == Span.Style.Link("a.pdf") })
        assertEquals("See `a.pdf`", (cells[2] as SideCell.End).exchange.answer)
    }

    @Test
    fun `the chat of a cleared page has no cells`() = assertEquals(
        emptyList<SideCell>(),
        SideCells().run {
            of(SideChat(listOf(exchange("one", "First."))))
            of(SideChat())
        },
    )
}
