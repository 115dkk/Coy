package dev.dkk115.coy.telling

import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FileState
import dev.dkk115.coy.core.toModel
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.End
import dev.dkk115.coy.model.HowFar
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.Net
import dev.dkk115.coy.model.Parcels
import dev.dkk115.coy.model.Session
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.Word
import dev.dkk115.coy.store.Outgoing
import dev.dkk115.coy.store.Passing
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class StayTest {
    private val now = 100 * 60_000L

    private fun computer(working: Boolean = false, link: Link = Link.Online("1"), lastThere: Long? = null) = Computer(
        "pc",
        "Office",
        link,
        lastThere,
        listOf(Session(SessionRef("pc", "a"), "Release", "", null, 0, working, null)),
        known = true,
    )

    private fun stay(
        vararg computers: Computer,
        outgoing: List<Outgoing> = emptyList(),
        pairing: Boolean = false,
        always: Boolean = false,
        inSight: Boolean = false,
        deciding: Boolean = false,
        files: FileWork = FileWork(),
    ) = stayFor(computers.toList(), outgoing, deciding, pairing, always, inSight, now, files)

    private fun message(state: Outgoing.State) = Outgoing("1", "pc", "a", null, false, "Go", 0, state, name = "n")

    @Test
    fun `holds while something goes on, and not a moment longer`() {
        assertEquals(1, stay(computer(working = true))?.working)
        assertNull("nothing works and nothing waits", stay(computer()))
        assertNotNull("a message is on its way", stay(computer(), outgoing = listOf(message(Outgoing.State.Going))))
        assertNull("one that waits for a computer that is away may wait for days", stay(computer(), outgoing = listOf(message(Outgoing.State.Waiting))))
        val gone = computer(link = Link.Reconnecting(9), lastThere = 0)
        assertNull("nor does one hold it for ever of which nobody knows whether it arrived", stay(gone, outgoing = listOf(message(Outgoing.State.Unsure))))
        assertNotNull("an answer waits for the connection", stay(gone, deciding = true))
        assertNotNull("the person is at the computer with the digits", stay(pairing = true))
    }

    @Test
    fun `one task that works alone says how far it is`() {
        val far = HowFar(2, 7, "Write")
        val works = computer(working = true).let { it.copy(sessions = listOf(it.sessions[0].copy(far = far, title = "Release\nof today"))) }
        assertEquals(Stay.Task("Release", far), stay(works)?.task)
        assertNull("it keeps no list", stay(computer(working = true))?.task)
        assertNull("its number would be the number of all", stay(works.copy(sessions = works.sessions + works.sessions))?.task)
        assertNull("the digits come first", stay(works, pairing = true)?.task)
        val lost = works.copy(link = Link.Reconnecting(1), lastThere = now)
        assertNull("nobody knows how far it is by now", stay(lost)?.task)
    }

    @Test
    fun `needs no leave while the app is in sight`() {
        assertNull(stay(computer(working = true), inSight = true))
        assertNotNull("but whoever wants it always sees that it is on", stay(computer(), always = true, inSight = true))
    }

    @Test
    fun `does not wait for ever for a computer that was switched off`() {
        val lost = Link.Reconnecting(5)
        assertNotNull(stay(computer(working = true, lost, lastThere = now - GIVE_UP_MS + 1)))
        assertNull(stay(computer(working = true, lost, lastThere = now - GIVE_UP_MS)))
        assertNotNull("unless that is what the person wants", stay(computer(working = true, lost, lastThere = 0), always = true))
        assertNull("one that threw the phone out is no reason", stay(computer(working = true, Link.Ended(End.Removed)), always = true))
    }

    @Test
    fun `files hold it while they can go on`() {
        val some = FileWork(setOf("pc"))
        assertEquals(true, stay(computer(), files = some)?.files)
        assertNull("the app is in sight and needs no leave", stay(computer(), files = some, inSight = true))
        val gone = computer(link = Link.Reconnecting(9), lastThere = 0)
        assertNull("the computer was switched off, and they go on when the app is opened", stay(gone, files = some))
        assertNull(stay(computer(), files = FileWork(setOf("laptop"))))
    }

    /** The right to read them ends with the service, and the person was told that they go as soon as the computer is there. */
    @Test
    fun `what another app has lent is held for as long as it takes`() {
        val gone = computer(link = Link.Reconnecting(9), lastThere = 0)
        assertNotNull(stay(gone, files = FileWork(setOf("pc"), lent = true)))
        assertNotNull("from the first moment on", stay(gone, files = FileWork(ready = true), inSight = true))
        assertNull(stay(computer(link = Link.Ended(End.Removed)), files = FileWork(setOf("pc"), lent = true)))
    }

    /** A notification was answered that had hung there for hours. The app slept as long, and has to find the computer first. */
    @Test
    fun `what the person has said about a file is brought to the computer`() {
        val back = computer(link = Link.Reconnecting(2), lastThere = 0)
        assertEquals(listOf("Office" to false), stay(back, files = FileWork(telling = setOf("pc")))?.computers)
        assertNull(stay(back, files = FileWork(telling = setOf("laptop"))))
        assertNull(stay(computer(link = Link.Ended(End.Removed)), files = FileWork(telling = setOf("pc"))))
    }

    @Test
    fun `what may not move holds nothing`() {
        fun work(net: Net, word: Word? = null, state: FileState = FileState.WAITING): FileWork {
            val files = mapOf("pc" to Parcels(listOf(FakeCore.file("1", state).toModel("pc")), known = true))
            return fileWorkOf(Passing(files, net = net, words = word?.let { mapOf("1" to it) }.orEmpty()), lent = false)
        }
        assertEquals(setOf("pc"), work(Net.Free).computers)
        assertEquals("it asks", emptySet<String>(), work(Net.Metered).computers)
        assertEquals("the phone wakes the app for it", emptySet<String>(), work(Net.Metered, Word.WifiOnly).computers)
        assertEquals(setOf("pc"), work(Net.Metered, Word.Anywhere).computers)
        assertEquals(emptySet<String>(), work(Net.Free, state = FileState.PAUSED).computers)
        assertEquals("the computer has to hear of it", setOf("pc"), work(Net.Metered, state = FileState.UNHEARD).computers)
    }
}
