package dev.dkk115.coy.core

import android.content.Context
import androidx.test.core.app.ApplicationProvider
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.net.Inet4Address
import java.net.NetworkInterface
import java.util.Base64

/** The book over the Rust library for this machine (`-PrealLibrary=<folder>`); skipped without it. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37])
class RealBookTest {
    @get:Rule val folder = TemporaryFolder()

    private val shelf = PlainShelf()
    private val marks = ApplicationProvider.getApplicationContext<Context>().getSharedPreferences("marks", Context.MODE_PRIVATE)
    private val book by lazy { RustBook(folder.root, PhoneKey(shelf), { PhoneSettings("Phone", "1.0", "en-US") }, marks) }

    @Before
    fun library() = assumeTrue("no library for this machine", System.getProperty("jna.library.path") != null)

    /** An invitation as a computer writes it, to a port of this machine that nobody listens on. */
    private fun invitation(): String {
        val here =
            NetworkInterface
                .getNetworkInterfaces()
                .asSequence()
                .flatMap { it.inetAddresses.asSequence() }
                .first { it is Inet4Address && !it.isLoopbackAddress }
        val bytes = ByteArray(32) { 7 } + ByteArray(16) { 9 } + byteArrayOf(0, 9) + byteArrayOf(1, 4) + here.address
        return "coy-pair:1:" + Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)
    }

    private inline fun <reified T : Exception> fails(crossinline call: suspend () -> Any?): T = runBlocking {
        try {
            call().let {}
        } catch (failure: Exception) {
            return@runBlocking failure as? T ?: throw failure
        }
        throw AssertionError("nothing failed")
    }

    @Test
    fun `an empty book opens, and a damaged one is put aside`() = runBlocking {
        assertNull(book.open())
        assertEquals(emptyList<Paired>(), book.list())
        folder.root.resolve("hosts.json").writeText("{")
        assertEquals(BookTrouble.Damaged, book.open())
        assertNull("it is told once", book.open())
        folder.root.resolve("hosts.json").writeText("""{"version":99,"hosts":[]}""")
        assertEquals(BookTrouble.Newer, book.open())
    }

    @Test
    fun `reads what the library wrote, and changes it`() = runBlocking {
        val id = "0123456789abcdef0123456789abcdef"
        assertNull(book.open())
        fails<ReachFailure.Invitation> { book.pair("coy-pair:1:nonsense") }
        assertEquals("a pairing began, so there is a key", 1, shelf.made)
        book.remove(id)
        assertEquals(emptyList<Paired>(), book.list())
    }

    @Test
    fun `a computer that nobody finds is unreachable, over the phone's own key`() = runBlocking {
        book.open()
        val pairing = book.pair(invitation())
        fails<ReachFailure.Unreachable> { pairing.compare() }
        assertTrue(book.list().isEmpty())
    }

    @Test
    fun `whoever cancels ends what waits`() = runBlocking {
        book.open()
        val pairing = book.pair(invitation())
        pairing.cancel()
        fails<ReachFailure.Cancelled> { pairing.compare() }
        Unit
    }

    @Test
    fun `what the signer says comes back whole`() = runBlocking {
        book.open()
        shelf.trouble = java.security.ProviderException("binder died")
        assertFalse(PhoneKey.isGone(fails<ReachFailure.Key> { book.pair(invitation()) }.why))
        shelf.trouble = null
        shelf.pair = null
        val way = book.way(Paired("x", "0123456789abcdef0123456789abcdef", "PC", 0))
        val observer =
            object : PhoneObserver {
                override fun updated(update: PhoneUpdate) = Unit
            }
        val failure =
            fails<ReachFailure> { way(observer) }
        // Which of the two the library looks for first is its own affair.
        if (failure !is ReachFailure.Missing) assertTrue("$failure", PhoneKey.isGone((failure as ReachFailure.Key).why))
    }
}
