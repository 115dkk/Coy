package dev.dkk115.coy.core

import dev.dkk115.coy.FakeBook
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class PairerTest {
    private val book = FakeBook()
    private val new = ArrayList<Paired>()
    private var network = true

    private fun TestScope.pairer() = Pairer(book, backgroundScope, { network }, onPaired = { new += it })

    private fun TestScope.after(pairer: Pairer, what: () -> Unit): Pairing {
        what()
        runCurrent()
        return pairer.state.value
    }

    @Test
    fun `from the code over the digits to the computer`() = runTest {
        val pairer = pairer()
        assertEquals(Pairing.Reaching, after(pairer) { pairer.read(CODE) })
        assertEquals("nobody may have to type them", Pairing.Reaching, after(pairer) { book.digits.complete("482913") })
        assertEquals(Pairing.Comparing("482913"), after(pairer) { advanceTimeBy(500) })
        assertEquals("the person at the computer decides, and nobody else", emptyList<Paired>(), new)
        val done = after(pairer) { book.verdict.complete(Unit) }
        assertEquals(Pairing.Done(new.single()), done)
        assertEquals("Office", new.single().name)
    }

    @Test
    fun `digits that the computer does not ask for are never seen`() = runTest {
        val pairer = pairer()
        val seen = ArrayList<Pairing>()
        backgroundScope.launch { pairer.state.collect(seen::add) }
        after(pairer) { pairer.read(CODE) }
        after(pairer) { book.digits.complete("482913") }
        after(pairer) { advanceTimeBy(100) }
        after(pairer) { book.verdict.complete(Unit) }
        after(pairer) { advanceTimeBy(1_000) }
        assertEquals(listOf(Pairing.Scanning(), Pairing.Reaching, Pairing.Done(new.single())), seen)
    }

    @Test
    fun `another code is said to be one, and the camera goes on`() = runTest {
        val pairer = pairer()
        assertEquals(Pairing.Scanning(other = true), after(pairer) { pairer.read("https://example.com") })
        assertEquals(0, book.tries)
        assertEquals("a damaged one is none either", Pairing.Scanning(other = true), after(pairer) { pairer.read("coy-pair:1:") })
        assertEquals(Pairing.Scanning(), after(pairer) { pairer.lookedAway() })
        assertEquals(Pairing.Reaching, after(pairer) { pairer.read(CODE) })
    }

    @Test
    fun `the camera reads a code many times, and it is tried once`() = runTest {
        val pairer = pairer()
        after(pairer) { repeat(5) { pairer.read(CODE) } }
        after(pairer) { pairer.read(CODE) }
        assertEquals(1, book.tries)
    }

    @Test
    fun `the code of a newer Coy asks for an update and not for another code`() = runTest {
        val pairer = pairer()
        assertEquals(Pairing.Over(PairingEnd.Version), after(pairer) { pairer.read("coy-pair:2:abc") })
    }

    @Test
    fun `nothing is dialled before the phone lets the app into the network`() = runTest {
        network = false
        val pairer = pairer()
        assertEquals(Pairing.NeedsNetwork, after(pairer) { pairer.read(CODE) })
        network = true
        assertEquals("with the code that was read, which is good for one try", Pairing.Reaching, after(pairer) { pairer.networkAllowed() })
        after(pairer) { pairer.networkAllowed() }
        assertEquals(1, book.tries)
    }

    @Test
    fun `whoever leaves cancels, wherever they are`() = runTest {
        for (steps in 0..2) {
            book.digits = CompletableDeferred()
            network = steps > 0
            val pairer = pairer()
            after(pairer) { pairer.read(CODE) }
            if (steps == 2) after(pairer) { book.digits.complete("482913") }
            book.cancelled.clear()
            assertEquals(Pairing.Scanning(), after(pairer) { pairer.leave() })
            assertEquals("after $steps steps", listOf("Office"), book.cancelled)
            after(pairer) { book.digits.complete("482913") }
            assertEquals("an answer that comes later changes nothing", Pairing.Scanning(), pairer.state.value)
        }
        assertTrue(new.isEmpty())
    }

    @Test
    fun `each end is told, and another code can be read after it`() = runTest {
        val ends =
            mapOf(
                ReachFailure.Expired() to PairingEnd.Expired,
                ReachFailure.Used() to PairingEnd.Used,
                ReachFailure.Unreachable() to PairingEnd.Unreachable,
                ReachFailure.Refused() to PairingEnd.Refused,
                ReachFailure.TimedOut() to PairingEnd.TimedOut,
                ReachFailure.Lost() to PairingEnd.Lost,
                ReachFailure.Cancelled() to PairingEnd.Cancelled,
                ReachFailure.Version() to PairingEnd.Version,
                ReachFailure.HostFailed() to PairingEnd.HostFailed,
                ReachFailure.Key("x") to PairingEnd.Key,
                NotSaved(ReachFailure.File("disk full")) to PairingEnd.NotSaved,
                ReachFailure.Protocol("x") to PairingEnd.Failed,
                IllegalStateException("x") to PairingEnd.Failed,
            )
        assertEquals("every one that the screen has words for", PairingEnd.entries.toSet(), ends.values.toSet())
        val pairer = pairer()
        for ((failure, end) in ends) {
            book.digits = CompletableDeferred()
            book.verdict = CompletableDeferred()
            after(pairer) { pairer.read(CODE) }
            after(pairer) { book.digits.complete("482913") }
            assertEquals(Pairing.Over(end), after(pairer) { book.verdict.completeExceptionally(failure) })
            assertEquals("the camera is off", Pairing.Over(end), after(pairer) { pairer.read("coy-pair:1:Other") })
            assertEquals(Pairing.Scanning(), after(pairer) { pairer.again() })
        }
        assertTrue(new.isEmpty())
    }

    private companion object {
        const val CODE = "coy-pair:1:Office"
    }
}
