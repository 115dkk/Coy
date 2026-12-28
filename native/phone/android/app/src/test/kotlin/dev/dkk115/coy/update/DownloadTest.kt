package dev.dkk115.coy.update

import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.security.MessageDigest

internal class FakePackages : Packages {
    var leave = true
    var next: App? = App("coy", 2, setOf("mine"))

    override fun allowed() = leave
    override fun installed() = App("coy", 1, setOf("mine"))
    override fun archive(file: java.io.File) = next
}

class DownloadTest {
    @get:Rule val folder = TemporaryFolder()
    private val file get() = folder.root.resolve("file.apk")
    private val room = Room { 100 }
    private val offer = Offer("0.2.0", 6, "", null, emptyList())

    private fun fails(why: Trouble, block: () -> Unit) {
        val failure = runCatching(block).exceptionOrNull()
        assertEquals(failure.toString(), why, (failure as? Failed)?.why)
    }

    private fun Server.fetch(space: Room = room) = runBlocking {
        source.fetch(offer.copy(address = "$address/apk"), file, space) {}
    }

    @Test
    fun `a broken response leaves bytes and a server can give the rest or start over`() {
        Server().use { server ->
            server.reply = {
                it.sendResponseHeaders(200, 6)
                it.responseBody.write("abc".toByteArray())
                it.responseBody.flush()
                it.close()
            }
            fails(Trouble.Offline) { server.fetch() }
            assertEquals("abc", file.readText())
            var range: String? = null
            server.reply = {
                range = it.requestHeaders.getFirst("Range")
                it.responseHeaders.add("Content-Range", "bytes 3-5/6")
                it.send(206, "def")
            }
            server.fetch(Room { 3 })
            assertEquals("bytes=3-", range)
            assertEquals("abcdef", file.readText())
            file.writeText("bad")
            server.reply = { it.send(200, "abcdef") }
            server.fetch()
            assertEquals("abcdef", file.readText())
        }
    }

    @Test
    fun `no room stops before a request and an incorrect range cannot be appended`() {
        Server().use { server ->
            var requests = 0
            server.reply = {
                requests++
                it.responseHeaders.add("Content-Range", "bytes 1-3/6")
                it.send(206, "def")
            }
            file.writeText("abc")
            fails(Trouble.NoRoom) { server.fetch(Room { 2 }) }
            assertEquals(0, requests)
            fails(Trouble.Damaged) { server.fetch() }
            assertFalse(file.exists())
            server.reply = { it.send(200, "wrong size") }
            fails(Trouble.Damaged) { server.fetch() }
            assertFalse(file.exists())
        }
    }

    @Test
    fun `a redirect can change address but not leave the lab over cleartext or take six hops`() {
        Server().use { first ->
            Server().use { second ->
                second.reply = { it.send(200, "abcdef") }
                first.reply = {
                    it.responseHeaders.add("Location", "${second.address}/file")
                    it.send(302)
                }
                first.fetch()
                assertEquals("abcdef", file.readText())
                file.delete()
                first.reply = {
                    it.responseHeaders.add("Location", "http://127.0.0.2/file")
                    it.send(307)
                }
                fails(Trouble.Refused) { first.fetch() }
                var requests = 0
                first.reply = {
                    requests++
                    it.responseHeaders.add("Location", "/again")
                    it.send(301)
                }
                fails(Trouble.Refused) { first.fetch() }
                assertEquals(6, requests)
            }
        }
    }

    @Test
    fun `only a complete newer archive for this app and its signer makes it through`() {
        val packages = FakePackages()
        fun bad(why: Trouble, one: Offer = offer) {
            file.writeText("abcdef")
            fails(why) { checkApk(file, one, packages) }
            assertFalse(file.exists())
        }
        bad(Trouble.Damaged, offer.copy(size = 7))
        bad(Trouble.Damaged, offer.copy(sha256 = "00".repeat(32)))
        packages.next = null
        bad(Trouble.Incompatible)
        packages.next = App("other", 2, setOf("mine"))
        bad(Trouble.Incompatible)
        packages.next = packages.installed()
        bad(Trouble.Incompatible)
        packages.next = App("coy", 2, setOf("another"))
        bad(Trouble.OtherKey)
        packages.next = App("coy", 2, emptySet())
        file.writeText("abcdef")
        val sum = MessageDigest.getInstance("SHA-256").digest(file.readBytes()).joinToString("") { "%02x".format(it) }
        checkApk(file, offer.copy(sha256 = sum), packages)
        assertTrue(file.exists())
    }
}
