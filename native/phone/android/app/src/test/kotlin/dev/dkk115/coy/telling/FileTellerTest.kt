package dev.dkk115.coy.telling

import dev.dkk115.coy.core.FakeCore.Companion.file
import dev.dkk115.coy.core.FileItem
import dev.dkk115.coy.core.FileState
import dev.dkk115.coy.core.toModel
import dev.dkk115.coy.model.Asking
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.FileRef
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.Net
import dev.dkk115.coy.model.Parcels
import dev.dkk115.coy.model.Session
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.store.Passing
import dev.dkk115.coy.ui.Place
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class FileTellerTest {
    private class Board : FileBoard {
        val hanging = LinkedHashMap<String, FileNote>()

        /** What made a sound. */
        val loud = ArrayList<String>()

        override fun put(note: FileNote, quietly: Boolean) {
            hanging[note.tag] = note
            if (!quietly) loud += note.tag
        }

        override fun takeFile(tag: String) {
            hanging -= tag
        }

        override fun filesThere() = hanging.keys.toSet()
    }

    private val board = Board()
    private val session = Session(SessionRef("pc", "a"), "Release", "", null, 0, true, null)
    private val computers = MutableStateFlow(listOf(Computer("pc", "Office", Link.Online("1"), sessions = listOf(session), known = true)))
    private val passing = MutableStateFlow(Passing())
    private val looking = MutableStateFlow<Looking?>(null)
    private val veiled = MutableStateFlow(false)
    private val teller = FileTeller(computers, passing, board, looking, veiled, CoroutineScope(Dispatchers.Unconfined)).also { it.start() }

    private fun files(vararg files: FileItem, net: Net = Net.Free, asking: Asking = Asking.OnMobile) {
        passing.value = Passing(mapOf("pc" to Parcels(files.map { it.toModel("pc") }, known = true)), asking, net)
    }

    private val ask = "${FileNote.ASKS}pc/true"
    private val came = "${FileNote.CAME}pc"

    @Test
    fun `asks once, says more quietly, and is gone when it is settled`() {
        files(file("1", FileState.OFFERED, agent = "a"), net = Net.Metered)
        assertEquals("Release", (board.hanging.getValue(ask) as FileNote.Asks).from)
        assertEquals(listOf(ask), board.loud)
        files(file("2", FileState.OFFERED), file("1", FileState.OFFERED), net = Net.Metered)
        assertEquals("another file is news", listOf(ask, ask), board.loud)
        files(file("2", FileState.OFFERED), net = Net.Metered)
        assertEquals("one less is none", 2, board.loud.size)
        assertEquals(1, (board.hanging.getValue(ask) as FileNote.Asks).question.files.size)
        files(file("2", FileState.WAITING))
        assertTrue(board.hanging.isEmpty())
    }

    @Test
    fun `a question that has become one about mobile data says so, and one that comes back with the network makes no sound`() {
        fun offered(net: Net) = files(file("1", FileState.OFFERED), net = net, asking = Asking.Always)
        offered(Net.Free)
        assertFalse((board.hanging.getValue(ask) as FileNote.Asks).question.metered)
        offered(Net.Metered)
        assertTrue((board.hanging.getValue(ask) as FileNote.Asks).question.metered)
        files(file("1", FileState.OFFERED), net = Net.None)
        assertTrue(board.hanging.isEmpty())
        offered(Net.Metered)
        assertTrue(ask in board.hanging)
        assertEquals(listOf(ask), board.loud)
    }

    @Test
    fun `tells what has come until the person has looked, and not what was there before`() {
        files(file("0", FileState.DONE), file("1", FileState.MOVING), file("2", FileState.MOVING))
        assertTrue(board.hanging.isEmpty())
        files(file("0", FileState.DONE), file("1", FileState.DONE), file("2", FileState.MOVING))
        files(file("0", FileState.DONE), file("1", FileState.DONE), file("2", FileState.DONE))
        assertEquals(listOf("1", "2"), (board.hanging.getValue(came) as FileNote.Came).files.map { it.ref.id })
        looking.value = Looking(Place.Files("pc"), list = false)
        assertTrue(board.hanging.isEmpty())
        looking.value = Looking(Place.Settings, list = false)
        files(file("3", FileState.MOVING))
        files(file("3", FileState.DONE))
        assertEquals("those from before were seen", listOf("3"), (board.hanging.getValue(came) as FileNote.Came).files.map { it.ref.id })
    }

    @Test
    fun `is silent about what the card in the open conversation says`() {
        looking.value = Looking(Place.Talk(SessionRef("pc", "a")), list = false)
        files(file("1", FileState.OFFERED, agent = "a"), net = Net.Metered)
        files(file("1", FileState.DONE, agent = "a"), net = Net.Metered)
        assertTrue(board.hanging.isEmpty())
        // The other one comes from an agent that is not being looked at.
        files(file("2", FileState.OFFERED, agent = "b"), file("1", FileState.DONE, agent = "a"), net = Net.Metered)
        assertEquals(listOf(ask), board.loud)
        files(file("2", FileState.DONE, agent = "b"), file("1", FileState.DONE, agent = "a"), net = Net.Metered)
        assertEquals(listOf("2"), (board.hanging.getValue(came) as FileNote.Came).files.map { it.ref.id })
    }

    @Test
    fun `one that the person swiped away does not come back with the next`() {
        files(file("1", FileState.MOVING), file("2", FileState.MOVING))
        files(file("1", FileState.DONE), file("2", FileState.MOVING))
        board.hanging.clear()
        files(file("1", FileState.DONE), file("2", FileState.DONE))
        assertEquals(listOf("2"), (board.hanging.getValue(came) as FileNote.Came).files.map { it.ref.id })
    }

    @Test
    fun `tells what is lost, and nothing of what the person sent and what arrived`() {
        files(file("1", FileState.MOVING, comes = false), file("2", FileState.MOVING, comes = false))
        files(file("1", FileState.DONE, comes = false), file("2", FileState.FAILED, comes = false))
        assertEquals(listOf("${FileNote.LOST}pc"), board.hanging.keys.toList())
    }

    @Test
    fun `what stands in no list is told of all the same`() {
        teller.lost("pc", listOf(file("1", FileState.FAILED, comes = false).toModel("pc")))
        files(file("2", FileState.MOVING, comes = false))
        assertEquals(listOf("1"), (board.hanging.getValue("${FileNote.LOST}pc") as FileNote.Lost).files.map { it.ref.id })
        computers.value = emptyList()
        assertTrue("the computer is removed", board.hanging.isEmpty())
    }

    @Test
    fun `what was paused in the notification can be gone on with there, until it goes on`() {
        files(file("1", FileState.MOVING))
        teller.paused(listOf(FileRef("pc", "1")))
        files(file("1", FileState.PAUSED, held = 10))
        val tag = "${FileNote.PAUSED}pc"
        assertTrue(tag in board.hanging && board.loud.isEmpty())
        files(file("1", FileState.WAITING, held = 10))
        assertTrue(board.hanging.isEmpty())
        files(file("1", FileState.PAUSED, held = 10))
        assertTrue("one that was paused in the app needs none, but this one was here", tag in board.hanging)
    }

    @Test
    fun `is written anew when the phone is locked, without a sound`() {
        files(file("1", FileState.OFFERED), net = Net.Metered)
        board.loud.clear()
        veiled.value = true
        assertTrue(board.loud.isEmpty() && ask in board.hanging)
    }
}
