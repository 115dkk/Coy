package dev.dkk115.coy.ui

import dev.dkk115.coy.ui.parts.Calm
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class CalmTest {
    private var now = 0L
    private val calm = Calm { now }

    @Test
    fun `what has just come takes no tap for 400 ms`() {
        calm.lies(100f, byHand = false)
        assertFalse(calm.takes())
        now = 399
        assertFalse(calm.takes())
        now = 400
        assertTrue(calm.takes())
    }

    @Test
    fun `what was moved takes none either, and each move counts anew`() {
        calm.lies(100f, byHand = false)
        now = 1_000
        calm.lies(100f, byHand = false)
        assertTrue("it was only laid out again", calm.takes())
        calm.lies(260f, byHand = false)
        assertFalse(calm.takes())
        now = 1_300
        calm.lies(300f, byHand = false)
        now = 1_500
        assertFalse(calm.takes())
        now = 1_700
        assertTrue(calm.takes())
    }

    @Test
    fun `what is about something else now takes none for as long, wherever it lies`() {
        calm.says("one file")
        assertTrue("it has just come, and says so where it lies", calm.takes())
        calm.says("one file")
        assertTrue(calm.takes())
        calm.says("two files")
        assertFalse(calm.takes())
        now = 400
        assertTrue(calm.takes())
    }

    @Test
    fun `whoever moves it themselves knows where it is`() {
        calm.lies(100f, byHand = true)
        assertTrue(calm.takes())
        calm.lies(40f, byHand = true)
        assertTrue(calm.takes())
    }
}
