package dev.dkk115.coy.core

import dev.dkk115.coy.core.FakeCore.Companion.add
import dev.dkk115.coy.core.FakeCore.Companion.cut
import dev.dkk115.coy.core.FakeCore.Companion.file
import dev.dkk115.coy.core.FakeCore.Companion.forever
import dev.dkk115.coy.core.FakeCore.Companion.reply
import dev.dkk115.coy.core.FakeCore.Companion.request
import dev.dkk115.coy.core.FakeCore.Companion.row
import dev.dkk115.coy.core.FakeCore.Companion.rowsAt
import dev.dkk115.coy.core.FakeCore.Companion.session
import dev.dkk115.coy.core.FakeCore.Companion.state
import dev.dkk115.coy.model.ComputerUpdate as ModelComputerUpdate
import dev.dkk115.coy.model.ComputerUpdate.Act
import dev.dkk115.coy.model.ComputerUpdate.Stand
import dev.dkk115.coy.model.Content
import dev.dkk115.coy.model.Decision
import dev.dkk115.coy.model.End
import dev.dkk115.coy.model.Fate
import dev.dkk115.coy.model.From
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.Reading
import dev.dkk115.coy.model.RequestRef
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.Trouble
import kotlin.coroutines.CoroutineContext
import kotlin.random.Random
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Runnable
import kotlinx.coroutines.async
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class CoresTest {
    private val core = FakeCore()
    private var clock = 1_000L

    private fun TestScope.home(): Cores = Cores(backgroundScope) { clock }.also {
        it.add("home", "Home", way = core.way)
        runCurrent()
    }

    private fun Cores.names() = computers.value.single().sessions.map { it.title }

    private fun Cores.texts(ref: SessionRef) = conversation(ref).value.rows.map { (it.content as Content.Reply).text }

    private val a = SessionRef("home", "a")

    @Test
    fun `a computer says from where the phone has reached it`() = runTest {
        val cores = home()
        for ((told, from) in listOf(ConnectedFrom.OUTSIDE to From.Outside, ConnectedFrom.VPN to From.Vpn, ConnectedFrom.HOME to From.Home)) {
            core.online(told)
            assertEquals(from, cores.computers.value.single().from)
        }
        core.away()
        assertEquals(From.Home, cores.computers.value.single().from)
    }

    @Test
    fun `edits of the list are made in their order`() = runTest {
        val cores = home()
        core.online()
        core.sessions(add(0, session("a"), session("b"), session("c")))
        core.sessions(cut(1, 1), add(0, session("d")), SessionEdit.Replace(2u, session("c", title = "C")))
        assertEquals(listOf("d", "a", "C"), cores.names())
        core.sessions(cut(0, 3, session("e")))
        assertEquals(listOf("e"), cores.names())
    }

    @Test
    fun `any edits that a core can tell leave the list that it means`() = runTest {
        val cores = home()
        val random = Random(7)
        var meant = emptyList<String>()
        var fresh = 0
        repeat(300) {
            val at = random.nextInt(meant.size + 1)
            val remove = random.nextInt(meant.size - at + 1)
            val insert = List(random.nextInt(4)) { "s${fresh++}" }
            meant = meant.take(at) + insert + meant.drop(at + remove)
            val edits = arrayListOf<SessionEdit>(cut(at, remove, *insert.map { session(it) }.toTypedArray()))
            if (meant.isNotEmpty()) random.nextInt(meant.size).let { edits += SessionEdit.Replace(it.toUInt(), session(meant[it], at = it.toLong())) }
            core.sessions(*edits.toTypedArray())
            assertEquals(meant, cores.names())
        }
    }

    @Test
    fun `an edit that does not fit throws, and another connection tells the list anew`() = runTest {
        val cores = home()
        core.online()
        core.sessions(add(0, session("a"), session("b")))
        val first = core.told.single()
        val wrong =
            listOf(
                cut(1, 5),
                add(7, session("x")),
                SessionEdit.Replace(4u, session("x")),
                SessionEdit.Replace(0u, session("b")),
                add(0, session("b")),
            )
        for (edit in wrong.take(1)) assertThrows(ObserverFailure::class.java) { core.sessions(edit) }
        assertEquals("what was right stays to be read", listOf("a", "b"), cores.names())
        runCurrent()
        assertEquals("another connection was made", 2, core.told.size)
        assertTrue("the first one was ended", "disconnect" in core.asked)
        first.updated(PhoneUpdate.Sessions(listOf(cut(0, 1)), more = false, known = true))
        assertEquals("the first one has nothing to say any more", listOf("a", "b"), cores.names())
        core.online()
        core.sessions(add(0, session("c")))
        assertEquals(listOf("c"), cores.names())
        for (edit in wrong.drop(1)) {
            clock += 10 * 60_000
            assertThrows("$edit", ObserverFailure::class.java) {
                core.sessions(add(0, session("a"), session("b")).takeIf { cores.names() == emptyList<String>() } ?: cut(0, 1, session("a"), session("b")), edit)
            }
            runCurrent()
            core.sessions(add(0, session("c")))
        }
    }

    @Test
    fun `whatever goes wrong while the news are taken in, another connection is made`() = runTest {
        val cores = Cores(backgroundScope)
        cores.onGivenBack = { _, _ -> error("no room on the disk") }
        cores.add("home", "Home", way = core.way)
        runCurrent()
        core.online()
        assertThrows(ObserverFailure::class.java) { core.tell(PhoneUpdate.GivenBack("a", "text")) }
        runCurrent()
        assertEquals("it does not look as if it stood while nobody tells anything any more", false, cores.computers.value.single().there)
        assertEquals(2, core.told.size)
        core.online()
        assertTrue(cores.computers.value.single().there)
    }

    @Test
    fun `a lost key ends the connection, and one that is out of order does not`() = runTest {
        val cores = Cores(backgroundScope)
        cores.add("home", "Home", way = core.way)
        runCurrent()
        core.away(problem = LinkProblem.Signer("the key did not sign: coy-key-busy: x"))
        assertEquals(Link.Reconnecting(1, Trouble.Key), cores.computers.value.single().link)
        core.away(problem = LinkProblem.Signer("the key did not sign: coy-key-gone: x"))
        runCurrent()
        assertEquals(Link.Ended(End.KeyGone), cores.computers.value.single().link)
        assertTrue("the library would try for ever", "disconnect" in core.asked)
    }

    @Test
    fun `a key that was out of order at the start is tried again with the app in front`() = runTest {
        val cores = Cores(backgroundScope)
        var busy = true
        cores.add("home", "Home") { observer -> if (busy) throw ReachFailure.Key("coy-key-busy: x") else core.way(observer) }
        runCurrent()
        assertEquals(Link.Ended(End.KeyBusy), cores.computers.value.single().link)
        busy = false
        cores.wake()
        runCurrent()
        core.online()
        assertTrue(cores.computers.value.single().there)
    }

    @Test
    fun `a computer whose lists are always wrong is given up, and can be tried again`() = runTest {
        val cores = home()
        repeat(4) {
            assertThrows(ObserverFailure::class.java) { core.sessions(cut(3, 1)) }
            runCurrent()
        }
        assertEquals(Link.Ended(End.Failed), cores.computers.value.single().link)
        assertEquals(4, core.told.size)
        cores.again("home")
        runCurrent()
        core.online()
        assertTrue(cores.computers.value.single().there)
    }

    @Test
    fun `what a computer said of its versions stands while it starts again`() = runTest {
        val cores = home()
        fun computer() = cores.computers.value.single()
        core.online()
        assertEquals(null to null, computer().update to computer().untoldSince)
        val ready =
            ComputerUpdate("1.0.0", UpdateStand.READY, "1.1.0", null, true, null, 0u, 0u, 900, null, listOf(UpdateAct.STOP, UpdateAct.RESTART_NOW))
        core.online(update = ready)
        val shown = ModelComputerUpdate("1.0.0", Stand.Ready, "1.1.0", restarts = true, checkedAt = 900, acts = setOf(Act.Stop, Act.RestartNow))
        assertEquals(shown to null, computer().update to computer().untoldSince)
        // The Coy there ends before the core does, and the new core is there before the new Coy.
        clock = 5_000
        core.online()
        assertEquals(shown to 5_000L, computer().update to computer().untoldSince)
        clock = 7_000
        core.away()
        core.online()
        assertEquals(shown to 5_000L, computer().update to computer().untoldSince)
        core.online(update = ready.copy(running = "1.1.0", stand = UpdateStand.NEWEST, version = null, restarts = false, acts = listOf(UpdateAct.CHECK)))
        assertEquals("1.1.0", computer().update?.running)
        assertNull(computer().untoldSince)
        for (act in Act.entries) cores.updateComputer("home", act)
        assertEquals(UpdateAct.entries.map { "update $it" }, core.asked.takeLast(5))
        cores.setCacheKeep(a, false)
        assertEquals("cache a false", core.asked.last())
    }

    @Test
    fun `what was loaded stays while the computer is away, and since when it is`() = runTest {
        val cores = home()
        core.online()
        core.sessions(add(0, session("a", working = true)))
        clock = 5_000
        core.away()
        with(cores.computers.value.single()) {
            assertEquals(5_000L, lastThere)
            assertEquals("a", sessions.single().title)
        }
        clock = 9_000
        core.away(attempt = 2)
        assertEquals("the later tries change nothing about that", 5_000L, cores.computers.value.single().lastThere)
        core.online()
        assertNull(cores.computers.value.single().lastThere)
    }

    @Test
    fun `an empty list says nothing until the core has told it`() = runTest {
        val cores = home()
        core.tell(PhoneUpdate.Sessions(emptyList(), more = false, known = false))
        assertFalse(cores.computers.value.single().known)
        core.sessions()
        assertTrue(cores.computers.value.single().known)
    }

    @Test
    fun `a conversation follows its edits, from the beginning again when it is opened again`() = runTest {
        val cores = home()
        core.online()
        core.sessions(add(0, session("a", at = 5)))
        cores.follow(a)
        runCurrent()
        core.rows("a", rowsAt(0, 0, reply("1", "one"), reply("2", "tw")), state = state(working = true))
        core.rows("a", row(1, reply("2", "two")))
        assertEquals(listOf("one", "two"), cores.texts(a))
        assertEquals(Reading.Open, cores.conversation(a).value.state)

        cores.leave(a)
        advanceTimeBy(1_000)
        cores.follow(a)
        runCurrent()
        assertEquals("a short look elsewhere closes nothing", 1, core.asked.count { it == "open a" })

        cores.leave(a)
        advanceTimeBy(60_000)
        assertTrue("close a" in core.asked)
        core.rows("a", row(1, reply("2", "late")))
        assertEquals("what comes late is not for anybody", listOf("one", "two"), cores.texts(a))
        cores.follow(a)
        runCurrent()
        assertEquals("the rows from before are there to be read", listOf("one", "two"), cores.texts(a))
        core.rows("a", rowsAt(0, 0, reply("1", "one"), reply("2", "two"), reply("3", "three")), state = state())
        assertEquals(listOf("one", "two", "three"), cores.texts(a))
        assertEquals("the list knows what was said last", "three", cores.computers.value.single().sessions.single().said)
        core.sessions(SessionEdit.Replace(0u, session("a", at = 9, working = true)))
        assertNull("and no more once the agent works on", cores.computers.value.single().sessions.single().said)
    }

    @Test
    fun `rows that would be wrong are noticed`() = runTest {
        val cores = home()
        cores.follow(a)
        runCurrent()
        core.rows("a", rowsAt(0, 0, reply("1", "one"), reply("2", "two")))
        assertThrows(ObserverFailure::class.java) { core.rows("a", row(0, reply("2", "x"))) }
        runCurrent()
        assertEquals("the conversation is opened on the new connection too", 2, core.asked.count { it == "open a" })
        core.rows("a", rowsAt(0, 0, reply("1", "one")))
        assertThrows(ObserverFailure::class.java) { core.rows("a", rowsAt(1, 0, reply("1", "one"))) }
    }

    @Test
    fun `a conversation that is not opened says so and can be opened again`() = runTest {
        val cores = home()
        core.onOpen = { throw PhoneFailure.Refused(null, "no such session") }
        cores.follow(a)
        runCurrent()
        assertEquals(Reading.Refused, cores.conversation(a).value.state)
        core.onOpen = {}
        cores.openAgain(a)
        runCurrent()
        core.rows("a", rowsAt(0, 0, reply("1", "one")))
        assertEquals(Reading.Open, cores.conversation(a).value.state)
        core.tell(PhoneUpdate.ConversationEnded("a"))
        assertEquals(Reading.Gone, cores.conversation(a).value.state)
    }

    @Test
    fun `a request is answered once, however often it is tapped`() = runTest {
        val cores = home()
        val taken = CompletableDeferred<Unit>()
        core.onAnswer = { taken.await() }
        core.tell(PhoneUpdate.Requests(listOf(request("r", "a"))))
        val ref = RequestRef("home", "r")
        assertTrue(cores.decide(ref, Decision.Allow))
        assertFalse(cores.decide(ref, Decision.Deny()))
        runCurrent()
        assertFalse(cores.decide(ref, Decision.Allow))
        assertEquals(Fate.Going(Decision.Allow), cores.fates.value[ref])
        taken.complete(Unit)
        runCurrent()
        assertEquals(Fate.Taken(Decision.Allow), cores.fates.value[ref])
        assertFalse(cores.decide(ref, Decision.Allow))
        assertEquals(listOf("r" to Answer.Allow), core.answers)
        core.tell(PhoneUpdate.Requests(emptyList()))
        assertTrue("nobody asks what became of it once it is gone", cores.fates.value.isEmpty())
    }

    @Test
    fun `an answer that did not arrive can be given again, one that came too late cannot`() = runTest {
        val cores = home()
        core.tell(PhoneUpdate.Requests(listOf(request("r", "a"), request("s", "a"))))
        core.onAnswer = { throw PhoneFailure.Protocol("?") }
        cores.decide(RequestRef("home", "r"), Decision.Allow)
        runCurrent()
        assertEquals(Fate.Failed, cores.fates.value[RequestRef("home", "r")])
        core.onAnswer = { throw PhoneFailure.NotAsked() }
        assertTrue(cores.decide(RequestRef("home", "r"), Decision.Deny("not now")))
        runCurrent()
        assertEquals(Fate.TooLate, cores.fates.value[RequestRef("home", "r")])
        assertFalse(cores.decide(RequestRef("home", "r"), Decision.Allow))
        assertEquals(Answer.Deny("not now"), core.answers.last().second)
    }

    @Test
    fun `an answer waits for the connection`() = runTest {
        val cores = home()
        core.tell(PhoneUpdate.Requests(listOf(request("r", "a"))))
        core.onAnswer = { forever() }
        cores.decide(RequestRef("home", "r"), Decision.AllowLasting)
        core.away()
        advanceTimeBy(10 * 60_000)
        assertEquals(Fate.Going(Decision.AllowLasting), cores.fates.value[RequestRef("home", "r")])
    }

    @Test
    fun `a connection that tells that it stands before it is in its place is waited for`() = runTest {
        val cores = Cores(backgroundScope)
        val made = CompletableDeferred<Unit>()
        cores.add("home", "Home") { observer ->
            core.way(observer).also { made.await() }
        }
        runCurrent()
        core.online()
        assertTrue(cores.computers.value.single().there)
        val sent = async { cores.send(a, "n1", "hello") }
        runCurrent()
        assertFalse(sent.isCompleted)
        made.complete(Unit)
        sent.await()
        assertEquals("under the name that it was given", listOf("n1"), core.names)
    }

    @Test
    fun `what is asked of a computer that is given up is refused, and does not hang`() = runTest {
        val cores = Cores(backgroundScope)
        cores.add("home", "Home") { throw IllegalStateException("no key") }
        runCurrent()
        assertEquals(Link.Ended(End.Failed), cores.computers.value.single().link)
        val refused = async { runCatching { cores.send(a, "n1", "hello") }.exceptionOrNull() }
        assertEquals(Refusal.Closed, (refused.await() as RefusedException).why)
    }

    @Test
    fun `the notes of the files are read off the thread of the screens, and what nobody wants by then is closed`() = runTest {
        val disk = ArrayDeque<Runnable>()
        val later =
            object : CoroutineDispatcher() {
                override fun dispatch(context: CoroutineContext, block: Runnable) {
                    disk += block
                }
            }
        val cores = Cores(backgroundScope, desk = CompletableDeferred<FileDesk?>(FakeDesk()), disk = later) { clock }
        cores.add("home", "Home", way = core.way)
        runCurrent()
        assertTrue("whoever draws the screens does not wait for them", core.files.isEmpty() && disk.size == 1)
        // The phone is connected with it once more while the disk still reads.
        cores.add("home", "Home", anew = true, way = core.way)
        runCurrent()
        assertEquals("two at a time would write the same notes", 1, disk.size)
        disk.removeFirst().run()
        runCurrent()
        assertTrue(core.files.single().stopped)
        disk.removeFirst().run()
        runCurrent()
        assertEquals(listOf(true, false), core.files.map { it.stopped })
        core.files(file("1", FileState.DONE))
        assertEquals(1, cores.files.value.getValue("home").all.size)
    }

    @Test
    fun `a computer that is removed takes everything with it`() = runTest {
        val cores = home()
        core.sessions(add(0, session("a")))
        core.tell(PhoneUpdate.Requests(listOf(request("r", "a"))))
        cores.remove("home")
        runCurrent()
        assertTrue(cores.computers.value.isEmpty())
        assertTrue("disconnect" in core.asked)
        core.sessions(cut(9, 9))
        assertTrue("its news are for nobody, wrong or not", cores.computers.value.isEmpty())
    }
}
