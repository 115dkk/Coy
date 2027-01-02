package dev.dkk115.coy.ui.reader

import org.junit.Assert.assertEquals
import org.junit.Test

class PagesTest {
    private val page = 7L

    private fun order(seen: IntRange, count: Int, room: Long = 100) = wanted(seen, count, room) { page }

    @Test
    fun `what is in sight is asked for first, then what comes, then what was before`() {
        assertEquals(listOf(4, 5, 6, 3), order(4..5, 60))
        assertEquals(listOf(0, 1), order(0..0, 60))
        assertEquals(listOf(58, 59, 57), order(58..59, 60))
        assertEquals("fewer pages than there were", listOf(1), order(2..3, 2))
    }

    @Test
    fun `pages that are large leave no room for those beside them, and are there themselves`() {
        assertEquals(listOf(4, 5), order(4..4, 60, room = 20))
        assertEquals(listOf(4, 5, 6), order(4..6, 60, room = 10))
    }

    @Test
    fun `the farthest pages go first, and none that would be asked for again`() {
        fun gone(held: IntRange, seen: IntRange, room: Long) = surplus(held.associateWith { page }, order(seen, 60, room), seen, room)
        assertEquals(emptySet<Int>(), gone(0..9, 5..5, room = 70))
        assertEquals(setOf(0, 1, 2, 3), gone(0..9, 8..8, room = 42))
        assertEquals("they have no room, and are looked at", setOf(3, 7), gone(3..7, 4..6, room = 10))
    }
}
