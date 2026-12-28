package dev.dkk115.coy.store

import android.content.Context
import android.net.Uri
import androidx.core.content.edit
import androidx.test.core.app.ApplicationProvider
import dev.dkk115.coy.core.Closing
import dev.dkk115.coy.core.Cores
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.file
import dev.dkk115.coy.core.FakeDesk
import dev.dkk115.coy.core.FakeSource
import dev.dkk115.coy.core.FileAct
import dev.dkk115.coy.core.FileDesk
import dev.dkk115.coy.core.FileProblem
import dev.dkk115.coy.core.FileState
import dev.dkk115.coy.core.Handed
import dev.dkk115.coy.core.LinkState
import dev.dkk115.coy.core.PhoneUpdate
import dev.dkk115.coy.core.Sources
import dev.dkk115.coy.core.StuckSource
import dev.dkk115.coy.model.Asking
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.FileRef
import dev.dkk115.coy.model.Net
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.Stage
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.yield
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.io.ByteArrayInputStream
import java.io.File
import java.util.concurrent.Executors
import kotlin.coroutines.CoroutineContext
import kotlin.time.Duration.Companion.milliseconds

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37])
class PorterTest {
    @get:Rule val folder = TemporaryFolder()

    private val context = ApplicationProvider.getApplicationContext<Context>()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)
    private val desk = FakeDesk()
    private val core = FakeCore()
    private val net = MutableStateFlow(Net.Free)
    private var ids = 0
    private var others: CoroutineDispatcher = Dispatchers.Unconfined
    private var disk: CoroutineDispatcher = Dispatchers.Unconfined
    private val lost = ArrayList<String>()
    private var time = 0L

    private fun porter(cores: Cores = connected(), scope: CoroutineScope = this.scope, started: suspend () -> Unit = {}) = Porter(
        cores,
        Sources(context, File(folder.root, "outgoing")),
        context.getSharedPreferences("files", Context.MODE_PRIVATE),
        net,
        scope,
        started,
        now = { time },
        newId = { "id${ids++}" },
        disk = disk,
        others = others,
        patience = 200.milliseconds,
        onLost = { computer, files -> lost += files.map { "$computer ${it.name} ${it.why}" } },
    ).also { it.start() }

    private fun connected() = Cores(scope, desk = CompletableDeferred<FileDesk?>(desk), disk = Dispatchers.Unconfined).also {
        it.add("pc", "Office", way = core.way)
        core.online()
    }

    private val did get() = core.files.last().did

    /** Waits for what another thread does, and goes on without it after [seconds]. */
    private fun until(seconds: Long, done: () -> Boolean) {
        val end = System.nanoTime() + seconds * 1_000_000_000
        while (!done() && System.nanoTime() < end) Thread.sleep(10)
    }

    private fun ref(id: String) = FileRef("pc", id)

    @Test
    fun `on Wi-Fi a file is taken without a word`() {
        val porter = porter()
        core.files(file("a", FileState.OFFERED))
        assertEquals(listOf("accept a"), did)
        assertEquals(true to emptyList<String>(), desk.rules.last())
        assertTrue(porter.passing.value.questions.isEmpty())
    }

    @Test
    fun `on mobile data it waits for an answer, which holds for this file alone`() {
        net.value = Net.Metered
        val porter = porter()
        core.files(file("b", FileState.OFFERED), file("a", FileState.OFFERED))
        assertTrue(did.isEmpty())
        assertEquals(false to emptyList<String>(), desk.rules.last())
        porter.answer(listOf(ref("a")), Reply.Now, metered = true)
        assertEquals(listOf("accept a"), did)
        assertEquals("it may move before it is taken", false to listOf("a"), desk.rules.last())
        assertEquals(listOf("b"), porter.passing.value.questions.single().files.map { it.ref.id })
    }

    @Test
    fun `one that is to wait for Wi-Fi is taken and does not move`() {
        net.value = Net.Metered
        val porter = porter()
        core.files(file("a", FileState.OFFERED))
        porter.answer(listOf(ref("a")), Reply.OnWifi, metered = true)
        core.files(file("a", FileState.WAITING))
        assertEquals(listOf("accept a"), did.distinct())
        assertEquals(false to emptyList<String>(), desk.rules.last())
        assertTrue(porter.passing.value.questions.isEmpty() && porter.passing.value.moving.isEmpty() && porter.passing.value.wantsWifi)
        porter.goNow(ref("a"))
        assertEquals(false to listOf("a"), desk.rules.last())
        assertFalse(porter.passing.value.wantsWifi)
    }

    @Test
    fun `the phone still wakes the app for it when the app was started for just that`() {
        net.value = Net.Metered
        val cores = connected()
        core.files(file("a", FileState.OFFERED))
        porter(cores).answer(listOf(ref("a")), Reply.OnWifi, metered = true)
        // Nobody has told of any file yet.
        val again = porter(Cores(scope, desk = CompletableDeferred<FileDesk?>(desk), disk = Dispatchers.Unconfined))
        assertTrue(again.passing.value.wantsWifi)
        core.files(file("a", FileState.PAUSED))
        assertFalse("the person holds it", porter(cores).passing.value.wantsWifi)
    }

    @Test
    fun `nothing moves at a computer that is away`() {
        val porter = porter()
        core.files(file("a", FileState.MOVING, held = 10))
        assertEquals(Stage.Moving, porter.passing.value.moving.single().stage)
        core.away()
        assertEquals(Stage.Waiting, porter.passing.value.moving.single().stage)
        core.online()
        assertEquals(Stage.Moving, porter.passing.value.moving.single().stage)
        core.tell(PhoneUpdate.Link(LinkState.Closed(Closing.Removed)))
        assertTrue("it threw the phone out", porter.passing.value.run { moving.isEmpty() && traffic.isEmpty() && questions.isEmpty() })
    }

    @Test
    fun `when the phone falls back to mobile data everything stops and one question comes`() {
        val porter = porter()
        core.files(file("a", FileState.MOVING, held = 400), file("b", FileState.WAITING, comes = false))
        assertTrue(porter.passing.value.questions.isEmpty())
        net.value = Net.Metered
        assertEquals(false to emptyList<String>(), desk.rules.last())
        assertEquals(listOf(true, false), porter.passing.value.questions.map { it.comes })
        porter.answer(listOf(ref("a")), Reply.No, metered = true)
        assertEquals("what was on its way is ended, not refused", listOf("cancel a"), did)
        net.value = Net.Free
        assertEquals(true to emptyList<String>(), desk.rules.last())
        assertTrue(porter.passing.value.questions.isEmpty())
    }

    @Test
    fun `the setting holds at once and after the next start`() {
        net.value = Net.Metered
        val cores = connected()
        porter(cores).ask(Asking.Never)
        assertEquals(true, desk.rules.last().first)
        core.files(file("a", FileState.OFFERED))
        assertEquals(listOf("accept a"), did)
        assertEquals(Asking.Never, porter(cores).asking.value)
    }

    @Test
    fun `an answer outlives the app and goes with its file`() {
        net.value = Net.Metered
        val cores = connected()
        core.files(file("a", FileState.WAITING))
        porter(cores).answer(listOf(ref("a")), Reply.Now, metered = true)
        desk.rules.clear()
        porter(cores)
        assertEquals(false to listOf("a"), desk.rules.last())
        core.files(file("a", FileState.FAILED, why = FileProblem.NO_SPACE))
        assertEquals("it may go on once there is room", listOf("a"), desk.rules.last().second)
        core.files(file("a", FileState.DONE))
        porter(cores)
        assertEquals(false to emptyList<String>(), desk.rules.last())
    }

    @Test
    fun `whoever goes on with one is asked like for any other, and one that waits for Wi-Fi still does`() {
        net.value = Net.Metered
        val porter = porter()
        core.files(file("a", FileState.PAUSED), file("b", FileState.WAITING))
        porter.answer(listOf(ref("b")), Reply.OnWifi, metered = true)
        core.files(file("a", FileState.PAUSED), file("b", FileState.PAUSED))
        porter.act(listOf(ref("a"), ref("b")), FileAct.Resume)
        core.files(file("a", FileState.WAITING, held = 400), file("b", FileState.WAITING))
        assertEquals(false to emptyList<String>(), desk.rules.last())
        assertEquals(listOf("a"), porter.passing.value.questions.single().files.map { it.ref.id })
        assertTrue(porter.passing.value.wantsWifi)
    }

    /** It hung there since the phone was at home, and the person takes the file on the train. */
    @Test
    fun `an answer to a question that does not speak of mobile data gives no leave for it`() {
        val porter = porter()
        porter.ask(Asking.Always)
        core.files(file("a", FileState.OFFERED))
        assertFalse(porter.passing.value.questions.single().metered)
        net.value = Net.Metered
        porter.answer(listOf(ref("a")), Reply.Now, metered = false)
        assertEquals(listOf("accept a"), did)
        core.files(file("a", FileState.WAITING))
        assertEquals(false to emptyList<String>(), desk.rules.last())
        assertTrue(porter.passing.value.questions.single().metered)
    }

    @Test
    fun `whoever says no before the app knows how the file stands ends it either way`() {
        porter().answer(listOf(ref("a")), Reply.No, metered = true)
        assertEquals(listOf("cancel a"), did)
    }

    @Test
    fun `the computers that have not heard yet what was said are known, and not for ever`() {
        val minute = 60_000L
        val porter = porter()
        core.files(file("a", FileState.OFFERED))
        assertTrue(porter.telling(10 * minute).isEmpty())
        porter.answer(listOf(ref("a")), Reply.Now, metered = true)
        assertEquals("the list has not told yet", setOf("pc"), porter.telling(10 * minute))
        core.files(file("a", FileState.WAITING, told = false))
        time += minute
        assertEquals(setOf("pc"), porter.telling(10 * minute))
        core.files(file("a", FileState.WAITING))
        assertTrue(porter.telling(10 * minute).isEmpty())
        core.files(file("a", FileState.WAITING, told = false))
        time += 10 * minute
        assertTrue("the computer is switched off", porter.telling(10 * minute).isEmpty())
    }

    @Test
    fun `one that is taken off the list stays off it`() {
        val cores = connected()
        core.files(file("a", FileState.DONE), file("b", FileState.DONE))
        porter(cores).hide(listOf(ref("a")))
        assertEquals(setOf("a"), porter(cores).passing.value.hidden)
        core.files(file("b", FileState.DONE))
        assertEquals("the computer has forgotten it too", emptySet<String>(), porter(cores).passing.value.hidden)
    }

    /** The computer may get a newer Coy next week. */
    @Test
    fun `one that failed and is taken off the list is given up`() {
        val porter = porter()
        core.files(file("a", FileState.FAILED, comes = false, why = FileProblem.TOO_OLD), file("b", FileState.DONE))
        porter.hide(listOf(ref("a"), ref("b")))
        assertEquals(listOf("cancel a"), did)
    }

    private fun copy(id: String) = File(folder.root, "outgoing/$id").apply { parentFile!!.mkdirs() }

    /** The app was ended while a share for the laptop waited. In the next run the other computer is the first that answers. */
    @Test
    fun `what waits for a computer that has told nothing yet is kept, whatever the others say`() {
        net.value = Net.Metered
        val cores = connected()
        val laptop = FakeCore()
        cores.expect(Computer("laptop", "Laptop"))
        copy("mine").writeText("a recording")
        copy("old").writeText("another")
        context.getSharedPreferences("files", Context.MODE_PRIVATE).edit(commit = true) {
            putStringSet("anywhere", setOf("mine"))
            putStringSet("hidden", setOf("mine"))
        }
        val porter = porter(cores)
        core.files(file("old", FileState.DONE, comes = false))
        assertTrue("it has not been sent", copy("mine").exists())
        assertFalse("and this one has", copy("old").exists())
        assertEquals(setOf("mine"), porter.passing.value.words.keys)
        assertEquals(setOf("mine"), porter.passing.value.hidden)
        cores.add("laptop", "Laptop", way = laptop.way)
        laptop.online()
        laptop.files(file("other", FileState.DONE))
        assertFalse("nobody knows of it", copy("mine").exists())
        assertTrue(porter.passing.value.words.isEmpty() && porter.passing.value.hidden.isEmpty())
    }

    /** A thread that does what it is given when a test says so. */
    private class Held : CoroutineDispatcher() {
        val waiting = ArrayDeque<Runnable>()

        override fun dispatch(context: CoroutineContext, block: Runnable) {
            waiting += block
        }

        fun all() {
            while (waiting.isNotEmpty()) waiting.removeFirst().run()
        }
    }

    @Test
    fun `a copy that has gone while the disk was asked about others is deleted too`() {
        val main = Held()
        val slow = Held().also { disk = it }

        fun settle() {
            while (main.waiting.isNotEmpty() || slow.waiting.isNotEmpty()) {
                main.all()
                slow.all()
            }
        }
        val scope = CoroutineScope(SupervisorJob() + main)
        val cores = Cores(scope, desk = CompletableDeferred<FileDesk?>(desk), disk = Dispatchers.Unconfined)
        val copies = listOf("a", "b").map { id -> copy(id).apply { writeText(id) } }
        cores.add("pc", "Office", way = core.way)
        porter(cores, scope)
        settle()
        core.online()
        settle()
        core.files(file("a", FileState.MOVING, comes = false), file("b", FileState.MOVING, comes = false))
        settle()
        core.files(file("a", FileState.DONE, comes = false), file("b", FileState.MOVING, comes = false))
        main.all()
        slow.all()
        assertEquals("the first one is over", listOf(false, true), copies.map { it.exists() })
        // The word of that is on its way back from the disk, and the news of the other one passes it.
        assertEquals(1, main.waiting.size)
        core.files(file("a", FileState.DONE, comes = false), file("b", FileState.DONE, comes = false))
        while (main.waiting.size > 1) main.waiting.removeLast().run()
        settle()
        assertEquals(listOf(false, false), copies.map { it.exists() })
        scope.cancel()
    }

    @Test
    fun `a copy goes too when its file is over before the word comes that it was taken`() {
        val porter = porter()
        val word = CompletableDeferred<Unit>()
        core.files.last().onSend = word::await
        Robolectric.setupContentProvider(FakeSource::class.java, FakeSource.AUTHORITY)
        val voice = File(folder.root, "voice.m4a").apply { writeText("1") }
        porter.send(Destination("pc", null), listOf(FakeSource.of(voice)), share = true, metered = false)
        assertTrue(copy("id0").exists())
        core.files(file("id0", FileState.DONE, comes = false))
        assertEquals("it still counts as one that is got ready", setOf("id0"), porter.passing.value.ready.keys)
        word.complete(Unit)
        assertTrue(porter.passing.value.ready.isEmpty())
        assertFalse(copy("id0").exists())
    }

    @Test
    fun `a computer that is removed takes along what was to go there, also the last one`() {
        net.value = Net.Metered
        val cores = connected()
        val porter = porter(cores)
        copy("a").writeText("a recording")
        core.files(file("a", FileState.UNHEARD, comes = false))
        porter.answer(listOf(ref("a")), Reply.Now, metered = true)
        copy("b").writeText("one that nobody has told of")
        porter.forget("pc")
        cores.remove("pc")
        assertEquals(emptyList<String>(), copy("a").parentFile!!.list().orEmpty().toList())
        assertTrue(porter.passing.value.words.isEmpty())
    }

    private fun shared(name: String, content: String): Uri = Uri.parse("content://other.app/$name").also {
        // A file of its own for each time it is read.
        shadowOf(context.contentResolver).registerInputStreamSupplier(it) { ByteArrayInputStream(content.toByteArray()) }
    }

    @Test
    fun `what is shared is sent in its order, each under an id that a message can speak of`() {
        val porter = porter()
        val files = listOf(shared("one", "1"), shared("two", "2"))
        val names = files.associateWith { Handed(it, "${it.lastPathSegment}.txt", 1) }
        val pieces = porter.send(Destination("pc", SessionRef("pc", "s")), files, names, share = true, metered = false)
        assertEquals(listOf(Piece("id0", "one.txt"), Piece("id1", "two.txt")), pieces)
        val sent = core.files.last().sent
        assertEquals(listOf("id0", "id1"), sent.map { it.id })
        assertEquals(listOf("one.txt", "two.txt"), sent.map { it.name })
        assertEquals(setOf("s"), sent.mapTo(HashSet()) { it.session })
        assertTrue(porter.passing.value.ready.isEmpty())
        assertEquals("on Wi-Fi nothing was said about mobile data", emptyList<String>(), desk.rules.last().second)
    }

    @Test
    fun `what the person takes back while it is got ready is not sent`() {
        val known = CompletableDeferred<Unit>()
        val porter = porter(started = known::await)
        porter.send(Destination("pc", null), listOf(shared("one", "1"), shared("two", "2")), share = true, metered = false)
        porter.act(listOf(ref("id0")), FileAct.Cancel)
        assertEquals(setOf("id1"), porter.passing.value.ready.keys)
        known.complete(Unit)
        assertEquals(listOf("id1"), core.files.last().sent.map { it.id })
        assertFalse(copy("id0").exists())
    }

    @Test
    fun `everything that is got ready for a computer is given up at once`() {
        val known = CompletableDeferred<Unit>()
        val porter = porter(started = known::await)
        porter.send(Destination("pc", null), listOf(shared("one", "1"), shared("two", "2")), share = true, metered = false)
        porter.send(Destination("laptop", null), listOf(shared("three", "3")), share = true, metered = false)
        assertEquals(setOf("id0", "id1"), porter.giveUpReadying("pc"))
        assertEquals(setOf("id2"), porter.passing.value.ready.keys)
        known.complete(Unit)
        assertTrue(core.files.last().sent.isEmpty() && listOf("id0", "id1").none { copy(it).exists() })
        assertTrue("there is nothing left to give up", porter.giveUpReadying("pc").isEmpty())
    }

    @Test
    fun `nor does it go on when it is taken back in the moment in which it is handed over`() {
        val cores = Cores(scope, desk = CompletableDeferred<FileDesk?>(desk), disk = Dispatchers.Unconfined)
        val made = CompletableDeferred<Unit>()
        cores.add("pc", "Office") { observer -> made.await().let { core.way(observer) } }
        val porter = porter(cores)
        porter.send(Destination("pc", null), listOf(shared("one", "1"), shared("two", "2")), share = true, metered = false)
        porter.act(listOf(ref("id0")), FileAct.Cancel)
        made.complete(Unit)
        assertEquals(listOf("cancel id0"), did)
        assertTrue(porter.passing.value.ready.isEmpty())
    }

    @Test
    fun `what cannot be sent at all is said to be`() {
        val cores = connected()
        val porter = porter(cores)
        core.tell(PhoneUpdate.Link(LinkState.Closed(Closing.Removed)))
        porter.send(Destination("pc", null), listOf(shared("one", "1")), share = true, metered = false)
        assertEquals(listOf("pc one PhoneRemoved"), lost)
        cores.remove("pc")
        porter.send(Destination("pc", null), listOf(shared("two", "2")), share = true, metered = false)
        assertEquals("whoever removed the computer knows", 1, lost.size)
    }

    /** It is in the list, where it can be cancelled, and the next share does not wait for it for long. */
    @Test
    fun `an app that never answers holds up nobody else`() {
        others = Executors.newCachedThreadPool().asCoroutineDispatcher()
        val main = CoroutineScope(SupervisorJob() + Executors.newSingleThreadExecutor().asCoroutineDispatcher())
        val porter =
            runBlocking(main.coroutineContext) {
                val cores =
                    Cores(
                        main,
                        desk = CompletableDeferred<FileDesk?>(desk),
                        disk = Dispatchers.Unconfined,
                    ).also { it.add("pc", "Office", way = core.way) }
                yield()
                core.online()
                porter(cores, main)
            }
        val stuck = Robolectric.setupContentProvider(StuckSource::class.java, "slow.app")
        Robolectric.setupContentProvider(FakeSource::class.java, FakeSource.AUTHORITY)
        val voice = File(folder.root, "voice.m4a").apply { writeText("a word") }
        val slow = List(20) { Uri.parse("content://slow.app/film$it") }
        main.launch {
            porter.send(Destination("pc", null), slow, share = true, metered = false)
            porter.send(Destination("pc", null), listOf(FakeSource.of(voice)), share = true, metered = false)
        }
        // The way for files is opened on that thread too, and a busy computer takes its time for it.
        until(30) { core.files.isNotEmpty() }
        // One after the other they would hold it up for four seconds.
        until(3) { core.files.last().sent.size >= 21 }
        assertEquals((slow.map { it.lastPathSegment } + "voice.m4a").toSet(), core.files.last().sent.mapTo(HashSet()) { it.name })
        assertEquals("content://slow.app/film0", core.files.last().sent.first { it.name == "film0" }.source)
        stuck.until.countDown()
        main.cancel()
    }

    @Test
    fun `what is sent over mobile data goes over it, and only when the person was told so`() {
        net.value = Net.Metered
        val porter = porter()
        porter.send(Destination("pc", null), listOf(shared("one", "1")), share = true, metered = true)
        assertEquals(listOf("id0"), desk.rules.last().second)
        core.files(file("id0", FileState.MOVING, comes = false))
        assertTrue(porter.passing.value.questions.isEmpty())
        // In a lift there was no network at all, and the sheet said nothing.
        net.value = Net.None
        porter.send(Destination("pc", null), listOf(shared("two", "2")), share = true, metered = false)
        net.value = Net.Metered
        core.files(file("id1", FileState.WAITING, comes = false))
        assertEquals(listOf("id1"), porter.passing.value.questions.single().files.map { it.ref.id })
    }

    @Test
    fun `no copy is longer than was said, and none fills the phone`() {
        val app = Robolectric.setupContentProvider(FakeSource::class.java, FakeSource.AUTHORITY)
        val outgoing = File(folder.root, "outgoing")
        val sources = Sources(context, outgoing) { (32L shl 20) - outgoing.walk().sumOf { it.length() } }
        val film = File(folder.root, "film").apply { writeBytes(ByteArray(3 shl 20)) }
        assertEquals(Sources.Source("$outgoing/a", borrowed = false), sources.take(sources.look(FakeSource.of(film)), "a", copy = true))
        assertArrayEquals(film.readBytes(), File(outgoing, "a").readBytes())
        app.claims = 10
        val endless = sources.look(FakeSource.of(File("/dev/zero")))
        assertEquals(10L, endless.size)
        for (copy in listOf(true, false)) assertEquals(Sources.Source("${endless.at}", borrowed = true), sources.take(endless, "b", copy))
        assertEquals(listOf("a"), outgoing.list().orEmpty().toList())
        app.calls = "a".repeat(1 shl 20)
        assertEquals("no screen has to draw all of that", 1_000, sources.look(endless.at).name.length)
    }

    @Test
    fun `a share is copied when it is small beside the room there is`() {
        val mega = 1_000_000L
        assertTrue(Sources.copies(listOf(5 * mega, 20 * mega), room = 1_000 * mega))
        assertFalse("a film is read where it lies", Sources.copies(listOf(3_000 * mega), room = 100_000 * mega))
        assertFalse("the phone is nearly full", Sources.copies(listOf(25 * mega), room = 200 * mega))
        assertFalse("nobody knows how large it is", Sources.copies(listOf(5 * mega, null), room = 100_000 * mega))
        assertTrue(Sources.isFromElsewhere(Uri.parse("content://media/external/file/1"), "dev.dkk115.coy"))
        for (own in listOf(
            "file:///data/data/dev.dkk115.coy/files/computers/hosts.json",
            "content://dev.dkk115.coy.androidx-startup/x",
            "content://0@dev.dkk115.coy.x/y",
        )) {
            assertFalse(own, Sources.isFromElsewhere(Uri.parse(own), "dev.dkk115.coy"))
        }
    }
}
