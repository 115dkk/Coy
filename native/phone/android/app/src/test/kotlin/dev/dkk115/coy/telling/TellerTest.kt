package dev.dkk115.coy.telling

import dev.dkk115.coy.core.Cores
import dev.dkk115.coy.core.Ending
import dev.dkk115.coy.core.Failure
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.add
import dev.dkk115.coy.core.FakeCore.Companion.cut
import dev.dkk115.coy.core.FakeCore.Companion.person
import dev.dkk115.coy.core.FakeCore.Companion.reply
import dev.dkk115.coy.core.FakeCore.Companion.request
import dev.dkk115.coy.core.FakeCore.Companion.rowsAt
import dev.dkk115.coy.core.FakeCore.Companion.session
import dev.dkk115.coy.core.FakeCore.Companion.state
import dev.dkk115.coy.core.FakeCore.Companion.stopped
import dev.dkk115.coy.core.PhoneFailure
import dev.dkk115.coy.core.PhoneUpdate
import dev.dkk115.coy.core.RowContent
import dev.dkk115.coy.core.RowItem
import dev.dkk115.coy.model.Decision
import dev.dkk115.coy.model.Fate
import dev.dkk115.coy.model.RequestRef
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.ui.Place
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

private class PlainShelf(vararg before: String) : Shelf {
    val notes = LinkedHashMap<String, Note>()
    val loud = ArrayList<String>()
    private val old = before.toMutableSet()

    override fun put(note: Note, quietly: Boolean) {
        notes[note.tag] = note
        if (!quietly) loud += note.tag
    }

    override fun take(tag: String) {
        notes -= tag
        old -= tag
    }

    override fun there() = notes.keys + old
}

@OptIn(ExperimentalCoroutinesApi::class)
class TellerTest {
    private val core = FakeCore()
    private val looking = MutableStateFlow<Looking?>(null)
    private val veiled = MutableStateFlow(false)
    private val a = SessionRef("pc", "a")
    private val r = RequestRef("pc", "r")

    private fun TestScope.teller(shelf: Shelf): Teller {
        val cores = Cores(backgroundScope) { 1_000 }
        cores.add("pc", "Office", way = core.way)
        runCurrent()
        core.online()
        return Teller(cores, shelf, looking, veiled, backgroundScope).also {
            it.start()
            runCurrent()
        }
    }

    private fun TestScope.told(vararg updates: PhoneUpdate) {
        updates.forEach(core::tell)
        runCurrent()
    }

    private fun asks(vararg ids: String) = PhoneUpdate.Requests(ids.map { request(it, "a") })

    private fun works(yes: Boolean, first: Boolean = false) = PhoneUpdate.Sessions(
        listOf(if (first) add(0, session("a", "Release", working = yes)) else cut(0, 1, session("a", "Release", working = yes))),
        false,
        true,
    )

    private fun end(ending: Ending, failure: Failure? = null) = RowItem("e", null, RowContent.TurnEnd(ending, 5u, null, null, failure))

    @Test
    fun `a request is told once, and goes away when it is settled elsewhere`() = runTest {
        val shelf = PlainShelf()
        teller(shelf)
        told(works(true, first = true), asks("r"))
        assertEquals("Release", (shelf.notes.values.single() as Note.Asks).session)
        assertEquals(Place.Asked(r), shelf.notes.values.single().place)
        told(works(true), asks("r", "s"))
        assertEquals("the first one makes no sound again", listOf("ask/pc/r", "ask/pc/s"), shelf.loud)
        told(asks("s"))
        assertEquals(setOf("ask/pc/s"), shelf.notes.keys)
        core.away()
        runCurrent()
        assertEquals("nobody knows that it is over", setOf("ask/pc/s"), shelf.notes.keys)
    }

    @Test
    fun `nothing is told that is before the person's eyes, nor later what they have seen`() = runTest {
        val shelf = PlainShelf()
        teller(shelf)
        looking.value = Looking(Place.Talk(a), list = false)
        told(works(true, first = true), asks("r"))
        assertTrue(shelf.notes.isEmpty())
        looking.value = null
        runCurrent()
        assertTrue("they know of it", shelf.notes.isEmpty())
        told(asks("r", "s"))
        assertEquals(setOf("ask/pc/s"), shelf.notes.keys)
        looking.value = Looking(Place.Settings, list = false)
        runCurrent()
        assertEquals("that is not in sight there", setOf("ask/pc/s"), shelf.notes.keys)
        looking.value = Looking(Place.Home, list = true)
        runCurrent()
        assertTrue(shelf.notes.isEmpty())
    }

    @Test
    fun `beside a task a request is told all the same, and that its work has ended stands there`() = runTest {
        val shelf = PlainShelf()
        teller(shelf)
        looking.value = Looking(Place.Side(a), list = false)
        told(works(true, first = true), asks("r"))
        assertEquals(setOf("ask/pc/r"), shelf.notes.keys)
        told(asks(), works(false))
        core.rows("a", rowsAt(0, 0, end(Ending.DONE)), state = state())
        runCurrent()
        assertEquals(emptySet<String>(), shelf.notes.keys)
    }

    @Test
    fun `a task that ends is told by how it ended`() = runTest {
        val shelf = PlainShelf()
        teller(shelf)
        for ((ending, failure) in listOf(Ending.DONE to null, Ending.FAILED to Failure("Rate limited", null, null), Ending.STOPPED to null)) {
            told(works(true, first = shelf.loud.isEmpty()))
            assertTrue("what is told of it is over once it works again", shelf.notes.isEmpty())
            told(works(false))
            told(PhoneUpdate.Conversation("a", listOf(rowsAt(0, 0, reply("1", "It is **done**."), end(ending, failure))), state()))
            when (val note = shelf.notes.values.singleOrNull()) {
                is Note.Ended -> assertEquals(Ending.DONE to "It is **done**.", ending to note.said)
                is Note.Failed -> assertEquals("Rate limited", note.why?.summary)
                is Note.Asks -> throw AssertionError("nobody asked")
                null -> assertEquals("whoever stopped it knows", Ending.STOPPED, ending)
            }
            // The next turn begins with a conversation that is told anew.
            advanceTimeBy(60_000)
            runCurrent()
        }
    }

    @Test
    fun `a limit is told with the plan that the computer makes a moment later, and one that goes on makes no sound`() = runTest {
        val shelf = PlainShelf()
        teller(shelf)
        told(works(true, first = true))
        told(works(false))
        told(PhoneUpdate.Conversation("a", listOf(rowsAt(0, 0, stopped("e", until = 9_000))), state()))
        assertTrue("it may still say when it goes on", shelf.notes.isEmpty())
        told(PhoneUpdate.Conversation("a", emptyList(), state(goesOnAt = 9_000)))
        val note = shelf.notes.values.single() as Note.Failed
        assertEquals(9_000L to 9_000L, note.goesOnAt to note.why?.limit?.until)
        told(works(true))
        assertTrue("the person has nothing to do about it", shelf.notes.isEmpty())
        assertEquals(1, shelf.loud.size)
    }

    @Test
    fun `the end of the turn before is not taken for the one that comes a moment later`() = runTest {
        val shelf = PlainShelf()
        teller(shelf)
        told(works(true, first = true))
        told(works(false))
        val before = arrayOf(reply("1", "Done before"), RowItem("d", null, RowContent.TurnEnd(Ending.DONE, 5u, null, null, null)), person("2", "And now?"))
        told(PhoneUpdate.Conversation("a", listOf(rowsAt(0, 0, *before)), state()))
        assertTrue(shelf.notes.isEmpty())
        told(PhoneUpdate.Conversation("a", listOf(rowsAt(3, 0, stopped("e", until = 9_000))), state(goesOnAt = 9_000)))
        assertEquals(9_000L, (shelf.notes.values.single() as Note.Failed).goesOnAt)
    }

    @Test
    fun `a limit without a plan is told all the same`() = runTest {
        val shelf = PlainShelf()
        teller(shelf)
        told(works(true, first = true))
        told(works(false))
        told(PhoneUpdate.Conversation("a", listOf(rowsAt(0, 0, stopped("e", until = 9_000))), state()))
        advanceTimeBy(3_100)
        runCurrent()
        assertNull((shelf.notes.values.single() as Note.Failed).goesOnAt)
    }

    @Test
    fun `a run of an automation without news tells nothing`() = runTest {
        val shelf = PlainShelf()
        teller(shelf)
        told(works(true, first = true))
        told(works(false))
        val rows = arrayOf(reply("1", "Two issues are urgent."), RowItem("2", null, RowContent.NothingNew), end(Ending.DONE))
        told(PhoneUpdate.Conversation("a", listOf(rowsAt(0, 0, *rows)), state()))
        advanceTimeBy(11_000)
        runCurrent()
        assertTrue(shelf.notes.isEmpty())
    }

    @Test
    fun `a computer that does not say how it ended leaves it at that`() = runTest {
        val shelf = PlainShelf()
        teller(shelf)
        told(works(true, first = true))
        told(works(false))
        assertTrue(shelf.notes.isEmpty())
        advanceTimeBy(11_000)
        runCurrent()
        assertNull((shelf.notes.values.single() as Note.Ended).said)
    }

    @Test
    fun `an answer on the notification goes to the computer once, and its fate is told there`() = runTest {
        val shelf = PlainShelf()
        val teller = teller(shelf)
        val held = CompletableDeferred<Unit>()
        core.onAnswer = { held.await() }
        told(works(true, first = true), asks("r"))
        var done = 0
        teller.decide(r, Decision.Allow) { done++ }
        teller.decide(r, Decision.Deny()) { done++ }
        runCurrent()
        assertEquals(1, core.answers.size)
        assertEquals(Fate.Going(Decision.Allow), (shelf.notes.values.single() as Note.Asks).fate)
        // The computer takes it off its list before it answers.
        told(asks())
        assertEquals("it still has something to say", 1, shelf.notes.size)
        held.complete(Unit)
        runCurrent()
        assertEquals(Fate.Taken(Decision.Allow), (shelf.notes.values.single() as Note.Asks).fate)
        assertEquals(2, done)
        assertEquals("only the request itself made a sound", listOf("ask/pc/r"), shelf.loud)
    }

    @Test
    fun `a button that is pressed after the request is over says so`() = runTest {
        val shelf = PlainShelf()
        val teller = teller(shelf)
        core.onAnswer = { throw PhoneFailure.NotAsked() }
        told(works(true, first = true), asks("r"))
        teller.decide(r, Decision.Allow)
        runCurrent()
        assertEquals(Fate.TooLate, (shelf.notes.values.single() as Note.Asks).fate)
    }

    @Test
    fun `a button of an earlier run finds its request, or takes its notification down`() = runTest {
        val shelf = PlainShelf("ask/pc/r", "ask/pc/old", "task/pc/a")
        val teller = teller(shelf)
        told(works(true, first = true), asks("r"))
        assertTrue("what the computer does not ask any more", "ask/pc/old" !in shelf.there())
        teller.decide(RequestRef("pc", "gone"), Decision.Allow)
        assertTrue(core.answers.isEmpty())
        teller.decide(r, Decision.Allow)
        runCurrent()
        assertEquals("r", core.answers.single().first)
    }

    @Test
    fun `an answer that does not arrive can be given again`() = runTest {
        val shelf = PlainShelf()
        val teller = teller(shelf)
        core.onAnswer = { throw PhoneFailure.Refused(null, "no") }
        told(works(true, first = true), asks("r"))
        teller.decide(r, Decision.Allow)
        runCurrent()
        assertEquals(Fate.Failed, (shelf.notes.values.single() as Note.Asks).fate)
        core.onAnswer = {}
        teller.decide(r, Decision.Allow)
        runCurrent()
        assertEquals(Fate.Taken(Decision.Allow), (shelf.notes.values.single() as Note.Asks).fate)
    }

    @Test
    fun `the words are written anew when the phone is locked, without a sound`() = runTest {
        val shelf = PlainShelf()
        teller(shelf)
        told(works(true, first = true), asks("r"))
        shelf.notes.clear()
        veiled.value = true
        runCurrent()
        assertEquals(setOf("ask/pc/r"), shelf.notes.keys)
        assertEquals(1, shelf.loud.size)
    }
}
