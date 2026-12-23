package dev.dkk115.coy.store

import android.content.Context
import androidx.test.core.app.ApplicationProvider
import dev.dkk115.coy.FakeBook
import dev.dkk115.coy.core.BookTrouble
import dev.dkk115.coy.core.Cores
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.add
import dev.dkk115.coy.core.FakeCore.Companion.session
import dev.dkk115.coy.core.Paired
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.Trouble
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37])
class ComputersTest {
    private val book = FakeBook()
    private val kept = ApplicationProvider.getApplicationContext<Context>().getSharedPreferences("test", Context.MODE_PRIVATE)
    private var network = true

    private fun TestScope.cores() = Cores(backgroundScope, mayUseNetwork = { network })

    private fun TestScope.start(cores: Cores) = Computers(book, cores, kept, backgroundScope, Remembered(folder.root), now = {
        9_000
    }, disk = StandardTestDispatcher(testScheduler)).also {
        it.start()
        runCurrent()
    }

    @get:Rule val folder = TemporaryFolder()

    private fun one(id: String, association: String = "$id-1", name: String = id) = Paired(id, association, name, pairedAt = 5, lastOnline = 7)

    @Test
    fun `all computers are connected to at the start`() = runTest {
        book.paired["a"] = one("a", name = "Office")
        book.paired["b"] = one("b")
        val cores = cores()
        val computers = start(cores)
        assertEquals(listOf("Office", "b"), cores.computers.value.map { it.name })
        assertEquals("when it was last there is known before it is there", 7L, cores.computers.value[0].lastThere)
        assertEquals(1, book.cores.getValue("b").told.size)
        assertTrue(computers.opened.value)
    }

    @Test
    fun `a computer that is connected once more keeps what is known of it`() = runTest {
        book.paired["a"] = one("a")
        val cores = cores()
        val computers = start(cores)
        val core = book.cores.getValue("a")
        core.online()
        core.sessions(add(0, session("s", "Release")))
        computers.paired(one("a", association = "a-2", name = "Desk"))
        runCurrent()
        val computer = cores.computers.value.single()
        assertEquals("Desk", computer.name)
        assertEquals("Release", computer.sessions.single().title)
        assertEquals("over the new way", 2, core.told.size)
        assertTrue("disconnect" in core.asked)
    }

    @Test
    fun `the list is there with the first frame, and the computer's own takes its place`() = runTest {
        book.paired["a"] = one("a", name = "Office")
        start(cores())
        val core = book.cores.getValue("a")
        core.online()
        core.sessions(add(0, session("s", "Release", folder = "/w", at = 5, working = true), session("t", "Fonts", at = 4)))
        advanceTimeBy(1_100)
        runCurrent()
        book.cores.clear()

        val cores = cores()
        val again = Computers(book, cores, kept, backgroundScope, Remembered(folder.root))
        again.start()
        val shown = cores.computers.value.single()
        assertEquals("before anything has run", listOf("Release" to true, "Fonts" to false), shown.sessions.map { it.title to it.working })
        assertEquals("/w", shown.sessions[0].folder)
        assertEquals("it is not there, whatever was so before", Link.Connecting(), shown.link)
        assertEquals("and was when this was written", 9_000L, shown.lastThere)
        runCurrent()
        val next = book.cores.getValue("a")
        next.online()
        assertEquals("the connection alone says nothing", 2, cores.computers.value.single().sessions.size)
        next.sessions(add(0, session("t", "Fonts", at = 6)))
        assertEquals(listOf("Fonts"), cores.computers.value.single().sessions.map { it.title })
    }

    @Test
    fun `what was known of a computer goes with it`() = runTest {
        for (removed in listOf(true, false)) {
            book.paired["a"] = one("a")
            val computers = start(cores())
            book.cores.getValue("a").online()
            book.cores.getValue("a").sessions(add(0, session("s", "Release")))
            computers.keep()
            assertEquals(1, folder.root.listFiles().orEmpty().size)
            // By the person, or because the file does not know it any more.
            if (removed) computers.remove("a") else book.paired.clear()
            runCurrent()
            val cores = cores()
            start(cores)
            assertTrue(cores.computers.value.isEmpty())
            assertEquals(0, folder.root.listFiles().orEmpty().size)
            book.cores.clear()
        }
    }

    @Test
    fun `renamed and removed, here and in the book`() = runTest {
        book.paired["a"] = one("a")
        val cores = cores()
        val computers = start(cores)
        computers.rename("a", "  Kitchen ")
        runCurrent()
        assertEquals("Kitchen", cores.computers.value.single().name)
        assertEquals("Kitchen", computers.all.value.getValue("a").name)
        computers.remove("a")
        runCurrent()
        assertTrue(cores.computers.value.isEmpty() && book.paired.isEmpty())
        assertTrue("disconnect" in book.cores.getValue("a").asked)
    }

    @Test
    fun `a damaged file is told until somebody has read it, also by the next start`() = runTest {
        book.trouble = BookTrouble.Damaged
        start(cores())
        // The library has put the file aside: the next start finds nothing wrong.
        book.trouble = null
        val computers = start(cores())
        assertEquals(BookTrouble.Damaged, computers.trouble.value)
        computers.forgetTrouble()
        assertNull(start(cores()).trouble.value)
    }

    @Test
    fun `one that cannot be read is told for as long as it is so`() = runTest {
        book.trouble = BookTrouble.Newer
        assertEquals(BookTrouble.Newer, start(cores()).trouble.value)
        book.trouble = null
        assertNull(start(cores()).trouble.value)
    }

    @Test
    fun `without leave for the network it says so, and not that the computer is away`() = runTest {
        network = false
        book.paired["a"] = one("a")
        val cores = cores()
        start(cores)
        assertEquals("before any try has failed", Link.Connecting(0, Trouble.LocalNetwork), cores.computers.value.single().link)
        val core = book.cores.getValue("a")
        core.away(attempt = 3)
        assertEquals(Link.Reconnecting(3, Trouble.LocalNetwork), cores.computers.value.single().link)
        network = true
        cores.wake()
        assertEquals("the leave was given", Link.Reconnecting(3), cores.computers.value.single().link)
        assertTrue("wake" in core.asked)
    }

    @Test
    fun `a core over a cable needs no leave`() = runTest {
        network = false
        val cores = cores()
        val core = FakeCore()
        cores.add("dev", "Dev", way = core.way)
        runCurrent()
        assertEquals(Link.Connecting(), cores.computers.value.single().link)
        assertFalse(cores.computers.value.single().there)
    }
}
