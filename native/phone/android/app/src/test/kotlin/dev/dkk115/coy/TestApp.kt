package dev.dkk115.coy

import android.app.Activity
import androidx.core.content.FileProvider
import com.sun.jna.Library
import com.sun.jna.Native
import dev.dkk115.coy.core.Book
import dev.dkk115.coy.core.BookTrouble
import dev.dkk115.coy.core.CallbackThreads
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeDesk
import dev.dkk115.coy.core.FileDesk
import dev.dkk115.coy.core.Paired
import dev.dkk115.coy.core.PairingTry
import dev.dkk115.coy.core.PhoneKey
import dev.dkk115.coy.core.PlainShelf
import dev.dkk115.coy.core.ReachFailure
import dev.dkk115.coy.core.RustBook
import dev.dkk115.coy.core.SharedFolder
import dev.dkk115.coy.core.Way
import dev.dkk115.coy.core.phoneSettings
import dev.dkk115.coy.model.FileAt
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.store.Gate
import dev.dkk115.coy.store.Piece
import dev.dkk115.coy.store.Slot
import dev.dkk115.coy.ui.parts.Shots
import dev.dkk115.coy.ui.smallPicture
import dev.dkk115.coy.update.Updates
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers

/** The app as it is, with a book of computers that a test writes. */
open class TestApp : CoyApp() {
    val book = FakeBook()

    override fun onCreate() {
        // Each test has a data folder of its own, and the provider of the first one's files would be asked for those of the next.
        val roots = FileProvider::class.java.getDeclaredField("sCache").apply { isAccessible = true }.get(null) as MutableMap<*, *>
        roots.clear()
        super.onCreate()
    }

    // Older screen fixtures still refer to the conversation-only store.
    val pieces = Fixtures()

    inner class Fixtures {
        val all get() = attaching.all
        fun add(ref: SessionRef, files: List<Piece>) = attaching.giveBack(Slot.Talk(ref), files)
        fun of(ref: SessionRef) = all.value[Slot.Talk(ref)].orEmpty()
    }

    /** Whether the phone has a lock, and who has been asked for. A test says yes by [opens]. */
    val asked = ArrayList<String>()
    var secure = true
    private var yes: () -> Unit = {}

    fun opens() = yes()

    val fakeDesk = FakeDesk()

    /** What a test puts in the place of GitHub and of Android's installer, before the first screen is there. */
    var renews: (() -> Updates)? = null
    override val updates by lazy { renews?.invoke() ?: super.updates }

    /** At once, so that a test sees what comes of it. A core that really runs reads its notes where the app does. */
    override val disk: CoroutineDispatcher get() = if (System.getProperty("coy.pairing") == null) Dispatchers.Unconfined else super.disk

    override val making: CoroutineDispatcher get() = Dispatchers.Unconfined

    /** Robolectric's own ImageDecoder ends the whole run now and then when another thread uses it. */
    override val shots by lazy { Shots(Dispatchers.Unconfined) { smallPicture(it) } }

    /** With a core that really runs the library's own. Its descriptors are copies: Android's way to give one away is a device's. */
    override fun desk(): FileDesk? {
        // A core that runs without a pairing passes no files, and its library takes none but its own.
        if (System.getProperty("coy.pairing") == null) return fakeDesk.takeIf { System.getProperty("coy.core").isNullOrEmpty() }
        CallbackThreads.keep()
        val folder = SharedFolder(this, { null }, sources, handOver = { opened -> opened.use { Native.load("c", Machine::class.java).dup(it.fd) } })
        return FileDesk.open(filesDir.resolve("files").path, folder)
    }

    /** As the library finds them, but for what only it knows. With a core that really runs it is the library itself. */
    override fun fileAt(url: String): FileAt? {
        if (!System.getProperty("coy.core").isNullOrEmpty()) return super.fileAt(url)
        if ("://" in url || url.startsWith("mailto:")) return null
        return FileAt(url.substringBefore(':'), url.substringAfter(':', "").toIntOrNull())
    }

    interface Machine : Library {
        fun dup(descriptor: Int): Int
    }

    override fun gate() = object : Gate {
        override fun there() = secure

        override fun ask(activity: Activity, why: String, onYes: () -> Unit) {
            asked += why
            yes = onYes
        }
    }

    /** With a core that really runs, the library's own; the key is in memory, since the Keystore is a device's. */
    override fun book(): Book =
        if (System.getProperty("coy.pairing") == null) book else RustBook.of(this, PhoneKey(PlainShelf())) { phoneSettings(this, BuildConfig.VERSION_NAME) }
}

/** Computers that a test makes up. One is connected by the code "coy-pair:1:" and its name. */
class FakeBook : Book {
    val paired = LinkedHashMap<String, Paired>()
    val cores = HashMap<String, FakeCore>()
    var trouble: BookTrouble? = null

    /** The digits, and the verdict of the person at the computer: a test gives them, or a failure. */
    var digits = CompletableDeferred<String>()
    var verdict = CompletableDeferred<Unit>()
    val cancelled = ArrayList<String>()
    var tries = 0

    override suspend fun open() = trouble

    override suspend fun list() = paired.values.toList()

    override suspend fun rename(id: String, name: String) {
        paired[id] = paired.getValue(id).copy(name = name.ifEmpty { id })
    }

    override suspend fun remove(id: String) {
        paired -= id
    }

    override fun way(one: Paired): Way = cores.getOrPut(one.id, ::FakeCore).way

    override suspend fun pair(code: String): PairingTry {
        val name = code.removePrefix("coy-pair:1:")
        if (name == code || name.isEmpty()) throw ReachFailure.Invitation()
        tries++
        return object : PairingTry {
            override suspend fun compare() = digits.await()

            override suspend fun finish(): Paired {
                verdict.await()
                return Paired(name, "$name-$tries", name, pairedAt = 0).also { paired[name] = it }
            }

            override fun cancel() {
                cancelled += name
            }
        }
    }
}
