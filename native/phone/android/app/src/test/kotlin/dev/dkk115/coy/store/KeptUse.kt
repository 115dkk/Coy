package dev.dkk115.coy.store

import android.content.SharedPreferences
import android.net.Uri
import android.os.Looper
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import dev.dkk115.coy.TestApp
import dev.dkk115.coy.core.Book
import dev.dkk115.coy.core.BookTrouble
import dev.dkk115.coy.core.FakeCore.Companion.add
import dev.dkk115.coy.core.FakeCore.Companion.file
import dev.dkk115.coy.core.FakeCore.Companion.forever
import dev.dkk115.coy.core.FakeCore.Companion.reply
import dev.dkk115.coy.core.FakeCore.Companion.rowsAt
import dev.dkk115.coy.core.FakeCore.Companion.session
import dev.dkk115.coy.core.FakeCore.Companion.state
import dev.dkk115.coy.core.FakeSource
import dev.dkk115.coy.core.FileRefusal
import dev.dkk115.coy.core.FileState
import dev.dkk115.coy.core.Paired
import dev.dkk115.coy.core.PhoneFailure
import dev.dkk115.coy.core.PhoneKey
import dev.dkk115.coy.core.PlainShelf
import dev.dkk115.coy.core.RustBook
import dev.dkk115.coy.model.Asking
import dev.dkk115.coy.model.FileRef
import dev.dkk115.coy.model.ModelChoice
import dev.dkk115.coy.model.RequestRef
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.ui.theme.Look
import dev.dkk115.coy.update.Clock
import dev.dkk115.coy.update.Server
import dev.dkk115.coy.update.Source
import dev.dkk115.coy.update.Update
import dev.dkk115.coy.update.Updates
import dev.dkk115.coy.update.release
import dev.dkk115.coy.update.send
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.robolectric.Robolectric
import org.robolectric.Shadows.shadowOf
import java.util.UUID

internal val home = SessionRef("home", "garden")
internal val work = SessionRef("work", "type")
internal val question = RequestRef("work", "colour")
private val choice = ModelChoice("anthropic", "opus", "high")

/** Robolectric calls onCreate before the test knows which home to put in place. */
class KeptApp : TestApp() {
    val opened = mutableSetOf<String>()
    private var next = 0L
    private var reading = false
    val marks by lazy { RustBook.of(this, PhoneKey(PlainShelf())) { error("no pairing") } }

    override fun getSharedPreferences(name: String, mode: Int): SharedPreferences {
        // The debug build alone looks for a connection from adb.
        if (name != "dev") opened += name
        return super.getSharedPreferences(name, mode)
    }

    val time = 1_800_000_000_000L
    override fun now() = time
    override fun uuid() = UUID(0, ++next)
    override fun desk() = fakeDesk

    // Before the book answers, the names and sessions must come from the phone alone.
    override fun book(): Book = if (reading) {
        object : Book by book {
            override suspend fun open(): BookTrouble? = awaitCancellation()
        }
    } else {
        book
    }

    override fun onCreate() = Unit

    fun start(source: Source? = null) {
        reading = source == null
        renews = {
            Updates(this, scope, { false }, { true }, source ?: Source(), clock = Clock(::now), version = "0.14.0", disk = Dispatchers.Unconfined)
        }
        super.onCreate()
    }
}

private fun until(what: String, done: () -> Boolean) {
    val end = System.nanoTime() + 10_000_000_000L
    while (!done()) {
        shadowOf(Looper.getMainLooper()).idle()
        check(System.nanoTime() < end) { "Still waiting for $what" }
        Thread.yield()
    }
}

internal fun KeptApp.usePhone() {
    book.trouble = BookTrouble.Damaged
    book.paired["home"] = Paired("home", "pair1", "Home", 1)
    book.paired["work"] = Paired("work", "pair2", "Work", 2)
    Server().use { server ->
        val offer = release("0.15.0")
        offer.getJSONArray("assets").getJSONObject(0).put("digest", "sha256:${"cd".repeat(32)}")
        server.reply = { it.send(200, JSONArray().put(offer).toString()) }
        start(server.source)
        updates.looks(false)
        updates.ask()
        until("an offer") { updates.state.value is Update.Found }
    }
    computers.rename("home", "Kitchen")
    computers.rename("work", "Studio")
    book.paired.values.forEach { marks.remember(it.association, "ab".repeat(32)) }
    book.cores.getValue("home").apply {
        online()
        sessions(add(0, session(home.session, "Plants", "garden", 601, working = true)))
    }
    book.cores.getValue("work").apply {
        online()
        sessions(add(0, session(work.session, "Fonts", "letters", 602)))
        cores.follow(work)
        rows(work.session, rowsAt(0, 0, reply("one", "Use the smaller one")), state = state())
    }
    computers.keep()
    drafts.task().setTextAndPlaceCursorAtEnd("Count the trees")
    drafts.answer(question, 1).setTextAndPlaceCursorAtEnd("Blue")
    listOf(home, work).forEach {
        drafts.message(it).setTextAndPlaceCursorAtEnd("More on ${it.session}\nplease")
        lastTalks.seen(it)
    }
    drafts.sideChat(work).setTextAndPlaceCursorAtEnd("Why this letter?")
    check(drafts.keep())
    models.choose("work", choice)
    looks.set(Look(Look.Theme.Dark, 1.25f))
    lock.set(true)
    keepConnected(true)
    filesForLater()
    sendMessages()
    runBlocking {
        check((attaching as Attachments).keep())
        check(porter.keep())
    }
    opened.toList().forEach { check(getSharedPreferences(it, 0).edit().commit()) }
}

private fun KeptApp.filesForLater() {
    Robolectric.setupContentProvider(FakeSource::class.java, FakeSource.AUTHORITY)
    val picture = cacheDir.resolve("seed.png")
    requireNotNull(javaClass.getResourceAsStream("/pictures/still.png")).use { input -> picture.outputStream().use { input.copyTo(it) } }
    val at = FakeSource.of(picture)
    attaching.pictures(Slot.Talk(home), listOf(at))
    until("a copy of the picture") { pieces.of(home).single().inside?.state != Inside.State.Preparing }
    check(pieces.of(home).single().inside?.state == Inside.State.Ready)
    val borrowed = Uri.parse("content://other.app/notes.txt")
    attaching.giveBack(Slot.Task, listOf(Piece("notes", "notes.txt", source = borrowed.toString(), metered = true)))
    val desk = book.cores.getValue("home")
    until("the file desk") { desk.files.isNotEmpty() }
    desk.files(file("large", FileState.WAITING), file("old", FileState.DONE), file("small", FileState.WAITING))
    porter.send(Destination("home", null), listOf(at), share = true, metered = false, ids = listOf("copy"))
    porter.send(Destination("home", null), listOf(borrowed), share = false, metered = false, ids = listOf("loan"))
    until("both shares") { desk.files.last().sent.size == 2 && porter.passing.value.ready.isEmpty() }
    check(sources.held("copy") == picture.length())
    porter.ask(Asking.Always)
    porter.answer(listOf(FileRef("home", "large")), Reply.OnWifi, true)
    porter.goNow(FileRef("home", "small"))
    porter.hide(listOf(FileRef("home", "old")))
    landIn(Uri.parse("content://documents/tree/books"))
}

private fun KeptApp.sendMessages() {
    val core = book.cores.getValue("home")
    core.onSend = { _, _ -> throw PhoneFailure.File("lost.jpg", FileRefusal.MISSING) }
    outbox.send(home, "Try this", listOf(Piece("lost", "lost.jpg", landed = true)))
    until("a refusal") { outbox.all.value.last().state == Outgoing.State.Refused }
    core.onSend = { _, _ -> throw PhoneFailure.Unknown("lost answer") }
    outbox.send(home, "Did this arrive?")
    until("a lost answer") { outbox.all.value.last().state == Outgoing.State.Unsure }
    book.cores.getValue("work").onSend = { _, _ -> forever() }
    outbox.send(work, "On the way")
    until("a send in progress") { outbox.all.value.last().state == Outgoing.State.Going }
    outbox.send(home, "Later", listOf(Piece("large", "large.mp4")))
    core.onStart = { _, _ -> forever() }
    val file = Piece("paper", "paper.pdf", source = "content://other.app/paper.pdf", metered = true)
    val withdrawn = outbox.start("home", "letters", "Not yet", listOf(Piece("stamp", "stamp.pdf")))
    until("the opening that will be withdrawn") { outbox.all.value.last().opening != null }
    check(outbox.takeBack(withdrawn) == "Not yet")
    outbox.start("home", "papers", "Read this", listOf(file), choice, ultracode = true)
    until("the name of the task") { outbox.all.value.last().opening != null }
}
