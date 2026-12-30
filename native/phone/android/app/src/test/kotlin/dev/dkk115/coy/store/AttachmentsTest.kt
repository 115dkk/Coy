package dev.dkk115.coy.store

import android.app.Application
import android.content.Context
import android.graphics.BitmapFactory
import androidx.test.core.app.ApplicationProvider
import dev.dkk115.coy.core.Attachment
import dev.dkk115.coy.core.Cores
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.file
import dev.dkk115.coy.core.FakeCore.Companion.rowsAt
import dev.dkk115.coy.core.FakeCore.Companion.state
import dev.dkk115.coy.core.FakeDesk
import dev.dkk115.coy.core.FakeSource
import dev.dkk115.coy.core.FileDesk
import dev.dkk115.coy.core.FileRefusal
import dev.dkk115.coy.core.FileState
import dev.dkk115.coy.core.PhoneFailure
import dev.dkk115.coy.core.PromptFile
import dev.dkk115.coy.core.RefusedFile
import dev.dkk115.coy.core.RowContent
import dev.dkk115.coy.core.RowItem
import dev.dkk115.coy.core.Sources
import dev.dkk115.coy.model.Cell
import dev.dkk115.coy.model.Cells
import dev.dkk115.coy.model.Net
import dev.dkk115.coy.model.SessionRef
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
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
import org.robolectric.annotation.Config
import java.io.File
import java.io.RandomAccessFile

@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], application = Application::class)
class AttachmentsTest {
    @get:Rule val folder = TemporaryFolder()
    private val context = ApplicationProvider.getApplicationContext<Context>()
    private val talk = Slot.Talk(SessionRef("pc", "a"))
    private val task = Slot.Task
    private val provider = Robolectric.setupContentProvider(FakeSource::class.java, FakeSource.AUTHORITY)

    private inner class Phone(test: TestScope, online: Boolean = true) {
        val disk = StandardTestDispatcher(test.testScheduler)
        val scope = CoroutineScope(test.backgroundScope.coroutineContext + SupervisorJob(test.backgroundScope.coroutineContext[kotlinx.coroutines.Job]))
        val core = FakeCore()
        val cores = Cores(scope, desk = CompletableDeferred<FileDesk?>(FakeDesk()), disk = disk)
        val porter =
            Porter(
                cores,
                Sources(context, folder.root.resolve("outgoing")),
                context.getSharedPreferences("p", 0),
                MutableStateFlow(Net.Free),
                scope,
                disk = disk,
                others = disk,
            )
        val out = Outbox(folder.root.resolve("outbox.json"), cores, scope, disk = disk, porter = porter)
        val draft = Attachments(folder.root, context.contentResolver, cores, porter, out, scope, disk, disk)
        val pieces get() = draft.all.value[task].orEmpty()
        val sent get() = core.files.last().sent
        fun end() = scope.cancel()

        init {
            cores.add("pc", "PC", way = core.way)
            test.runCurrent()
            if (online) core.online()
        }
    }

    private fun source(name: String, large: Boolean = false): File {
        val file = folder.newFile()
        file.writeBytes(requireNotNull(javaClass.getResourceAsStream("/pictures/$name")).use { it.readBytes() })
        if (large) RandomAccessFile(file, "rw").use { it.setLength(PICTURE_BYTES + 1) }
        return file
    }

    @Test
    fun `the previous conversation list is upgraded in place and a task keeps a separate list`() = runTest {
        val old = folder.newFile("pieces.json")
        old.writeText("""[{"computer":"pc","session":"a","files":[{"id":"old","name":"note","landed":true}]}]""")
        val phone = Phone(this)
        val note = Piece("old", "note", true)
        assertEquals(listOf(note), phone.draft.all.value[talk])
        phone.draft.files(task, listOf(FakeSource.of(source("still.jpg"))), true)
        runCurrent()
        val file = phone.pieces.single()
        assertTrue(file.metered && file.inside == null && phone.sent.isEmpty())
        phone.end()
        val next = Phone(this)
        assertEquals(listOf(note), next.draft.take(talk))
        assertEquals(listOf(file), next.pieces)
    }

    @Test
    fun `the bytes alone identify the four originals despite a misleading name`() = runTest {
        val phone = Phone(this)
        provider.calls = "folder/other\\rea\u0001l.fake"
        val formats = listOf("png", "jpg", "gif", "webp")
        val files = formats.map { source("still.$it") }
        phone.draft.pictures(task, files.map(FakeSource::of))
        assertTrue(phone.pieces.all { it.inside?.state == Inside.State.Preparing })
        runCurrent()
        for ((index, piece) in phone.pieces.withIndex()) {
            val picture = requireNotNull(piece.inside)
            assertEquals(formats[index], Inside.State.Ready, picture.state)
            assertEquals("real.${formats[index]}", piece.name)
            assertArrayEquals(files[index].readBytes(), File(picture.path).readBytes())
        }
    }

    @Test
    fun `an open keyboard stream survives the grant and the draft becoming an outgoing message`() = runTest {
        val phone = Phone(this)
        val file = source("still.png")
        phone.draft.pictures(task, listOf(FakeSource.of(file)), brief = true)
        file.delete()
        val piece = phone.draft.take(task).single()
        phone.out.start("pc", null, "read", listOf(piece))
        assertTrue(phone.out.all.value.single().awaitsFiles)
        runCurrent()
        assertEquals("image/png", phone.core.prompts.single().single().mime)
        assertTrue(phone.core.openings.isEmpty())
        assertFalse(File(piece.inside!!.path).exists())
    }

    @Test
    fun `a small photo that was taken upright is sent as it is seen`() = runTest {
        val phone = Phone(this)
        val file = source("upright.jpg")
        phone.draft.pictures(task, listOf(FakeSource.of(file)))
        runCurrent()
        val picture = requireNotNull(phone.pieces.single().inside)
        assertEquals(Inside.State.Ready, picture.state)
        val seen = BitmapFactory.decodeFile(picture.path)
        assertEquals(24 to 48, seen.width to seen.height)
    }

    @Test
    fun `large still pictures are resized with EXIF applied and large animations stay out`() = runTest {
        val phone = Phone(this)
        val files = listOf(source("turned.jpg"), source("moving.gif", true), source("moving.webp", true), folder.newFile(), source("still.jpg", true))
        phone.draft.pictures(task, files.map(FakeSource::of))
        runCurrent()
        assertEquals(listOf("Ready", "TooLarge", "TooLarge", "Unreadable", "Ready"), phone.pieces.map { it.inside?.state?.name })
        val bitmap = BitmapFactory.decodeFile(phone.pieces.first().inside!!.path)
        assertEquals(4096, bitmap.height)
        assertTrue(bitmap.width < 128)
        assertTrue(phone.pieces.last().inside!!.bytes in 1..PICTURE_BYTES)
    }

    @Test
    fun `decodable other formats are converted and the ninth picture is refused`() = runTest {
        val phone = Phone(this)
        val formats = listOf("bmp", "heic", "avif")
        val files = formats.map { source("still.$it") } + List(6) { source("still.jpg") }
        phone.draft.pictures(task, files.map(FakeSource::of))
        runCurrent()
        assertEquals(Inside.State.TooLarge, phone.pieces.last().inside!!.state)
        for ((i, format) in formats.withIndex()) {
            val inside = phone.pieces[i].inside!!
            if (BitmapFactory.decodeFile(files[i].path) == null) {
                assertEquals(format, Inside.State.Unreadable, inside.state)
            } else {
                assertEquals(format, Inside.State.Ready, inside.state)
                assertTrue(inside.mime in setOf("image/jpeg", "image/png"))
            }
        }
    }

    @Test
    fun `the phone stays within the presentation limits including base64 padding`() {
        val prompt = File("../../../desktop/crates/coy-presentation/src/prompt.rs").readText()
        fun bound(key: String) = Regex("const $key: usize = ([0-9_]+);").find(prompt)!!.groupValues[1].replace("_", "").toLong()
        assertEquals(bound("MOST"), MOST_PICTURES.toLong())
        assertTrue(PICTURE_BYTES <= bound("PICTURE_BYTES"))
        assertTrue((TOTAL_BYTES + 2 * MOST_PICTURES) / 3 * 4 <= bound("PICTURES_BASE64"))
        val pictures = List(6) { Piece("$it", "a", inside = Inside("$it", "image/png", Inside.State.Ready, PICTURE_BYTES)) }
        assertEquals(Inside.State.TooLarge, pictures.limited().last().inside!!.state)
    }

    @Test
    fun `preparation order is not prompt order and a received row replaces the message with its thumbnail`() = runTest {
        val phone = Phone(this)
        val ref = talk.ref
        val first = Piece("a", "first.png", inside = Inside("/a", "image/png"))
        val second = Piece("b", "second.png", inside = Inside("/b", "image/png"))
        fun Piece.ready() = copy(inside = inside!!.copy(state = Inside.State.Ready))
        val bad = Piece("bad", "bad.png", inside = Inside("/bad", "", Inside.State.Unreadable))
        phone.out.send(ref, "look", listOf(first, second, bad, Piece("file", "logo.png", true)))
        phone.out.prepared(second.ready())
        runCurrent()
        assertTrue(phone.core.prompts.isEmpty())
        phone.out.prepared(first.ready())
        runCurrent()
        val prompt = phone.core.prompts.single()
        assertEquals(listOf(PromptFile("/a", "first.png", "image/png"), PromptFile("/b", "second.png", "image/png")), prompt)
        val text = "look\n\n`./logo.png`"
        assertTrue("send a $text" in phone.core.asked)
        phone.cores.follow(ref)
        val pictures = prompt.map { Attachment(it.name, it.mime, "small-${it.name}") }
        val row = RowContent.Person(text, phone.core.names, pictures, false, emptyList(), null)
        phone.core.rows("a", rowsAt(0, 0, RowItem("1", null, row)), state = state())
        val conversation = phone.cores.conversation(ref).value
        assertTrue(unseen(phone.out.all.value, conversation).isEmpty())
        val bubble = Cells().of(conversation).single() as Cell.Bubble
        assertEquals("look", bubble.text)
        assertEquals(listOf("first.png", "second.png", "logo.png"), bubble.attached)
        assertEquals(pictures.map { it.thumbnail }, bubble.thumbnails)
    }

    @Test
    fun `file refusals and copies survive until dropped forgotten or delivered`() = runTest {
        val orphan = folder.newFolder("attached").resolve("old").apply { writeText("gone") }
        val partial = orphan.resolveSibling("old.part").apply { writeText("unfinished") }
        val phone = Phone(this)
        assertFalse(orphan.exists() || partial.exists())
        phone.draft.pictures(talk, List(2) { FakeSource.of(source("still.png")) })
        runCurrent()
        val (a, b) = phone.draft.all.value.getValue(talk)
        phone.draft.drop(talk, a.id)
        phone.core.onSend = { _, _ -> throw PhoneFailure.File(b.name, FileRefusal.MISSING) }
        phone.out.send(talk.ref, "read", phone.draft.take(talk))
        runCurrent()
        assertFalse(File(a.inside!!.path).exists())
        assertTrue(File(b.inside!!.path).exists())
        phone.end()
        val again = Phone(this)
        val refused = again.out.all.value.single()
        assertEquals(Outgoing.State.Refused, refused.state)
        assertEquals(RefusedFile(b.name, FileRefusal.MISSING), refused.refusedFile)
        again.out.forget("pc")
        runCurrent()
        assertFalse(File(b.inside.path).exists())
    }

    @Test
    fun `an app killed before opening during opening while transferring and during sending resumes each step`() = runTest {
        val draft = Phone(this, online = false)
        draft.draft.files(task, listOf(FakeSource.of(source("still.jpg"))), false)
        val picked = draft.draft.take(task).single()
        draft.out.start("pc", "/w", "copy", listOf(picked))
        runCurrent()
        assertTrue(draft.core.openings.isEmpty())
        draft.end()
        val opening = Phone(this)
        opening.core.onStart = { _, _ -> awaitCancellation() }
        runCurrent()
        val request = opening.core.openings.single()
        opening.end()
        val transferring = Phone(this)
        runCurrent()
        assertEquals(request, transferring.core.openings.single())
        assertEquals("new", transferring.sent.single().session)
        assertEquals(picked.id, transferring.sent.single().id)
        assertTrue(transferring.out.all.value.single().awaitsFiles)
        transferring.end()
        val sending = Phone(this)
        sending.core.onSend = { _, _ -> awaitCancellation() }
        sending.core.files(file(picked.id, FileState.DONE, comes = false, name = "logo.jpg"))
        runCurrent()
        assertTrue(sending.core.openings.isEmpty())
        assertTrue(sending.sent.isEmpty())
        val name = sending.core.names.single()
        sending.end()
        val last = Phone(this)
        runCurrent()
        assertTrue(last.core.openings.isEmpty() && last.sent.isEmpty())
        assertEquals(name, last.core.names.single())
        assertTrue("send new copy\n\n`./logo.jpg`" in last.core.asked)
        assertEquals(Outgoing.State.Arrived, last.out.all.value.single().state)
    }

    @Test
    fun `a restored folder without an offer uses the saved transfer id and needs no second opening`() = runTest {
        val phone = Phone(this)
        phone.draft.files(task, listOf(FakeSource.of(source("still.jpg"))), true)
        val picked = phone.draft.take(task).single()
        phone.out.start("pc", null, "use", listOf(picked))
        runCurrent()
        phone.end()
        val next = Phone(this)
        next.core.files()
        runCurrent()
        assertTrue(next.core.openings.isEmpty())
        assertEquals(picked.id, next.sent.single().id)
        assertEquals("new", next.sent.single().session)
        assertTrue(next.core.prompts.isEmpty())
    }

    @Test
    fun `a ready picture is kept on restart and goes away with the computer`() = runTest {
        val phone = Phone(this)
        phone.draft.pictures(talk, listOf(FakeSource.of(source("still.png"))))
        runCurrent()
        val picture = phone.draft.all.value.getValue(talk).single()
        phone.end()
        val next = Phone(this)
        assertEquals(picture, next.draft.all.value.getValue(talk).single())
        val file = File(picture.inside!!.path)
        assertTrue(file.exists())
        next.draft.forget("pc")
        runCurrent()
        assertFalse(file.exists())
    }

    @Test
    fun `taking back stops transfers and the empty task is archived even after a restart`() = runTest {
        val phone = Phone(this)
        phone.draft.files(task, listOf(FakeSource.of(source("still.png"))), false)
        val id = phone.out.start("pc", null, "logo", phone.draft.take(task))
        runCurrent()
        val file = phone.sent.single().id
        phone.core.away()
        assertEquals("logo", phone.out.takeBack(id) { phone.draft.giveBack(task, it) })
        runCurrent()
        assertTrue("cancel $file" in phone.core.files.last().did)
        assertFalse(file == phone.pieces.single().id)
        phone.end()
        val again = Phone(this)
        runCurrent()
        assertTrue("archive new" in again.core.asked)
        assertTrue(again.core.prompts.isEmpty() && again.out.all.value.isEmpty())
        assertEquals(phone.pieces, again.pieces)
    }
}
