package dev.dkk115.coy.store

import dev.dkk115.coy.core.Cores
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.file
import dev.dkk115.coy.core.FakeDesk
import dev.dkk115.coy.core.FileDesk
import dev.dkk115.coy.core.FileState
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.End
import dev.dkk115.coy.model.Leave
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.Session
import dev.dkk115.coy.model.SessionRef
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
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
class MessagesWithFilesTest {
    @get:Rule val folder = TemporaryFolder()

    private val core = FakeCore()
    private val a = SessionRef("home", "a")
    private val voice = Piece("1", "voice.m4a")

    private fun TestScope.cores() = Cores(backgroundScope, desk = CompletableDeferred<FileDesk?>(FakeDesk()), disk = Dispatchers.Unconfined) { 1_000 }.also {
        it.add("home", "Home", way = core.way)
        runCurrent()
        core.online()
    }

    private fun TestScope.outbox(cores: Cores) =
        Outbox(folder.root.resolve("outbox.json"), cores, backgroundScope, { 1_000 }, StandardTestDispatcher(testScheduler))

    private fun TestScope.pieces(cores: Cores): Attachments {
        val context = androidx.test.core.app.ApplicationProvider.getApplicationContext<android.content.Context>()
        val disk = StandardTestDispatcher(testScheduler)
        val porter =
            Porter(
                cores,
                dev.dkk115.coy.core.Sources(context, folder.root),
                context.getSharedPreferences("p", 0),
                kotlinx.coroutines.flow.MutableStateFlow(dev.dkk115.coy.model.Net.Free),
                backgroundScope,
                disk = disk,
                others = disk,
            )
        return Attachments(folder.root, context.contentResolver, cores, porter, outbox(cores), backgroundScope, disk, disk)
    }

    private fun sent() = core.asked.filter { it.startsWith("send") }

    private fun moving(state: FileState = FileState.MOVING, name: String = "voice.m4a") = file("1", state, comes = false, name = name)

    @Test
    fun `a message waits for its file, says its name there, and holds up no other`() = runTest {
        val box = outbox(cores())
        core.files(moving())
        box.send(a, "Write this down", listOf(voice))
        box.send(a, "And fix the readme")
        runCurrent()
        assertEquals(listOf("send a And fix the readme"), sent())
        assertTrue(box.all.value.first().awaitsFiles)
        core.files(moving(FileState.DONE, "voice (2).m4a"))
        runCurrent()
        assertEquals("send a Write this down\n\n`./voice (2).m4a`", sent().last())
    }

    @Test
    fun `the app is ended while a message waits, and its file arrives meanwhile`() = runTest {
        val cores = cores()
        core.files(moving())
        outbox(cores).send(a, "Write this down", listOf(voice))
        runCurrent()
        val again = outbox(cores)
        runCurrent()
        assertTrue("it has not gone", sent().isEmpty() && again.all.value.single().awaitsFiles)
        core.files(moving(FileState.DONE))
        runCurrent()
        assertEquals("send a Write this down\n\n`./voice.m4a`", sent().last())
    }

    @Test
    fun `one whose file is lost goes without it when the person says so, or comes back with it`() = runTest {
        val box = outbox(cores())
        core.files(moving(FileState.FAILED))
        val id = box.send(a, "Write this down", listOf(voice, Piece("2", "there.txt", landed = true)))
        runCurrent()
        assertTrue("nobody decides that for them", sent().isEmpty())
        var back = emptyList<Piece>()
        assertEquals("Write this down", box.takeBack(id) { back = it })
        assertEquals(listOf("1", "2"), back.map { it.id })
        val again = box.send(a, "Write this down", back + Piece("3", "slides.pdf"))
        box.withoutFiles(again) { it.id == "1" }
        core.files(file("3", FileState.MOVING, comes = false, name = "slides.pdf"), moving(FileState.FAILED))
        runCurrent()
        assertTrue("the other one is on its way", sent().isEmpty())
        core.files(file("3", FileState.DONE, comes = false, name = "slides.pdf"), moving(FileState.FAILED))
        runCurrent()
        assertEquals("send a Write this down\n\n`./there.txt`\n`./slides.pdf`", sent().single())
    }

    @Test
    fun `the files of a message that is being written outlive the app, and where they landed is known for good`() = runTest {
        val cores = cores()
        val pieces = pieces(cores)
        core.files(moving())
        val slot = Slot.Talk(a)
        pieces.giveBack(slot, listOf(voice))
        pieces.giveBack(slot, listOf(voice, Piece("2", "b")))
        runCurrent()
        assertEquals(listOf("1", "2"), pieces(cores).all.value.getValue(slot).map { it.id })
        core.files(moving(FileState.DONE, "voice (2).m4a"))
        runCurrent()
        core.files()
        runCurrent()
        assertEquals(Piece("1", "voice (2).m4a", landed = true), pieces(cores).all.value.getValue(slot).first())
        pieces.drop(slot, "2")
        assertEquals(listOf("1"), pieces.take(slot).map { it.id })
        runCurrent()
        assertTrue(pieces(cores).all.value.isEmpty())
    }

    /** The folder for them is made on another thread, and the phone may have changed its network until that is done. */
    @Test
    fun `what may move is what was said last, also when nobody could hear it at first`() = runTest {
        val desk = FakeDesk()
        val ready = CompletableDeferred<FileDesk?>()
        val cores = Cores(backgroundScope, desk = ready, disk = Dispatchers.Unconfined) { 1_000 }
        cores.letMove(Leave(all = true, these = emptySet()))
        runCurrent()
        ready.complete(desk)
        cores.letMove(Leave(all = false, these = setOf("1")))
        runCurrent()
        assertEquals(false to listOf("1"), desk.rules.last())
    }

    private val now = 10 * RECENT_TALK_MS

    private fun computer(id: String, link: Link = Link.Online("1"), vararg sessions: String) =
        Computer(id, id, link, sessions = sessions.map { Session(SessionRef(id, it), it, "", null, 0, false, null) })

    @Test
    fun `a share goes into the conversation of the last hour, else into the downloads`() {
        val pc = computer("pc", sessions = arrayOf("a", "b"))
        fun talk(session: String, ago: Long, computer: String = "pc") = LastTalk(SessionRef(computer, session), now - ago)
        assertEquals(SessionRef("pc", "b"), talkFor(pc, listOf(talk("b", RECENT_TALK_MS - 1)), now))
        assertNull(talkFor(pc, listOf(talk("b", RECENT_TALK_MS)), now))
        assertNull("it is archived by now", talkFor(pc, listOf(talk("gone", 5)), now))
        assertNull(talkFor(pc, listOf(talk("a", 5, "laptop")), now))

        val laptop = computer("laptop")
        val away = computer("away", Link.Reconnecting(3))
        val over = computer("over", Link.Ended(End.Removed))
        assertEquals("laptop", computerFor(listOf(over, away, pc, laptop), listOf(talk("a", 5, "laptop")), now)?.id)
        assertEquals("one that is there", "pc", computerFor(listOf(over, away, pc, laptop), emptyList(), now)?.id)
        assertEquals("it goes when it is back", "away", computerFor(listOf(over, away), emptyList(), now)?.id)
        assertNull(computerFor(listOf(over), emptyList(), now))
    }

    @Test
    fun `a new way to a computer closes the files of the old one first, and forgets them with it`() = runTest {
        val desk = FakeDesk()
        val cores = Cores(backgroundScope, desk = CompletableDeferred<FileDesk?>(desk), disk = Dispatchers.Unconfined) { 1_000 }
        cores.add("home", "Home", way = core.way)
        runCurrent()
        val first = core.files.single()
        cores.add("home", "Home", anew = true, way = core.way)
        runCurrent()
        assertTrue(first.stopped)
        assertEquals(2, core.files.size)
        core.online()
        core.files(file("1", FileState.DONE), file("2", FileState.MOVING))
        assertEquals(listOf("1", "2"), cores.files.value.getValue("home").all.map { it.ref.id })
        // Before it has said what there is, what was seen stays.
        core.files(known = false)
        assertEquals(2, cores.files.value.getValue("home").all.size)
        // And what is sent meanwhile stands beside it, for it is there before the core has heard of it.
        cores.add("home", "Home", anew = true, way = core.way)
        runCurrent()
        core.files(file("3", FileState.UNHEARD, comes = false), known = false)
        assertEquals(listOf("3", "1", "2"), cores.files.value.getValue("home").all.map { it.ref.id })
        assertFalse(cores.files.value.getValue("home").known)
        core.online()
        core.files(file("3", FileState.WAITING, comes = false))
        assertEquals(listOf("3"), cores.files.value.getValue("home").all.map { it.ref.id })
        val closing = cores.closingFiles("home")
        cores.remove("home")
        cores.forgetFiles("a-1", closing)
        runCurrent()
        assertTrue(core.files.last().stopped)
        assertEquals(listOf("a-1"), desk.forgotten)
        assertTrue(cores.files.value.isEmpty())
        assertEquals("sent nowhere", false, cores.sendFiles("home", emptyList()))
    }
}
