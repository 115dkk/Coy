package dev.dkk115.coy.ui.side

import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.ui.Place
import dev.dkk115.coy.ui.Places
import dev.dkk115.coy.ui.words
import org.junit.Assert.assertEquals
import org.junit.Test

class CommandTest {
    /** The cases of the desktop (`commands.rs`). */
    @Test
    fun `a side question may be written behind its command`() {
        assertEquals("why this file?\nand not that", besideIn("/btw why this file?\nand not that "))
        assertEquals(listOf("", "", ""), listOf("/btw", " /BTW ", "/side").map(::besideIn))
        assertEquals(List(6) { null }, listOf("/btwx why", "btw why", "so /btw why", "/ btw", "/btw/a", "").map(::besideIn))
    }

    @Test
    fun `an app that was ended there opens there again`() {
        val place = Place.Side(SessionRef("pc", "a"))
        assertEquals(place, Places.place(place.words()))
    }

    @Test
    fun `the way back to the conversation leaves what lies over it, and does not go through it twice`() {
        val talk = Place.Talk(SessionRef("pc", "a"))
        val places = Places().apply { listOf(talk, Place.Side(talk.ref), Place.Settings).forEach(::go) }
        places.backTo(talk)
        assertEquals(listOf(Place.Home, talk), places.stack.toList())
        places.home()
        places.go(Place.Side(talk.ref))
        places.backTo(talk)
        assertEquals("one that opened it otherwise comes there all the same", talk, places.stack.last())
    }
}
