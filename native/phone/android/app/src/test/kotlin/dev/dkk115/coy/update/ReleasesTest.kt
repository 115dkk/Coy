package dev.dkk115.coy.update

import android.app.Application
import com.sun.net.httpserver.HttpExchange
import com.sun.net.httpserver.HttpServer
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.net.InetSocketAddress

internal class Server : AutoCloseable {
    private val http = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
    val address = "http://127.0.0.1:${http.address.port}"
    val source = Source("$address/list")

    @Volatile var reply: (HttpExchange) -> Unit = { it.send(404) }

    init {
        http.createContext("/") { request -> request.use { reply(it) } }
        http.start()
    }

    override fun close() = http.stop(0)
}

internal fun HttpExchange.send(status: Int, text: String = "") {
    val bytes = text.toByteArray()
    sendResponseHeaders(status, bytes.size.toLong())
    responseBody.write(bytes)
}

private const val EVERY = "[Every commit](https://github.com/115dkk/Coy/compare/v0.1.0...v0.2.0)"

internal fun release(version: String, address: String = "https://github.com/download", trial: Boolean = false): JSONObject {
    val asset = JSONObject().put("name", "coy-phone-$version.apk").put("size", 6).put("state", "uploaded").put("browser_download_url", address)
    val words = listOf("Words", "## Changes since the last one", "", "* **$version**", "### More", "Next", "", EVERY, "", "## Files", "Ignored")
    return JSONObject()
        .put("tag_name", "v$version")
        .put("draft", false)
        .put("prerelease", trial)
        .put("assets", JSONArray().put(asset))
        .put("body", words.joinToString("\r\n"))
}

internal fun version(text: String) = requireNotNull(Version.read(text))

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class)
class ReleasesTest {
    @Test
    fun `the channels take only newer uploaded phone releases`() {
        val list =
            JSONArray()
                .put(release("1.0.0"))
                .put(release("1.1.0-pre.10", trial = true))
                .put(release("1.1.0-pre.9"))
                .put(release("2.0.0").put("draft", true))
                .put(release("3.0.0").put("tag_name", "runtime-v3.0.0"))
                .put(release("4.0.0").put("assets", JSONArray()))
                .put(release("5.0.0").put("draft", "false"))
                .put(release("6.0.0").apply { getJSONArray("assets").getJSONObject(0).put("state", "starter") })
                .put(release("7.0.0").apply { getJSONArray("assets").getJSONObject(0).put("name", "coy-phone-6.0.0.apk") })
                .put(release("8.0.0+build"))
                .put(release("9.0.0-pre.01"))
                .put(JSONObject.NULL)
                .put(release("10.0.0").put("tag_name", "10.0.0"))
        fun next(text: String) = newest(list, version(text), Source())?.version
        assertEquals("1.1.0-pre.10", next("0.9.0"))
        assertEquals("1.1.0-pre.10", next("1.1.0-pre.9"))
        assertNull(next("1.0.0"))
        list.put(release("1.1.0")).put(release("1.2.0", trial = true)).put(release("1.3.0-pre.1"))
        assertEquals("1.1.0", next("1.0.0"))
        assertEquals("1.3.0-pre.1", next("1.1.0-pre.10"))
        assertNull(next("2.0.0"))
        assertTrue(version("1.0.0-pre.1") < version("1.0.0-pre.a"))
        assertTrue(version("1.0.0-pre.a") < version("1.0.0-pre.a.1"))
        assertTrue(version("1.0.0-pre.a.1") < version("1.0.0"))
    }

    @Test
    fun `the news stop at the next heading and at the installed version`() {
        val sum = "a1".repeat(32)
        val list =
            JSONArray()
                .put(release("0.1.0"))
                .put(release("0.3.0").apply { getJSONArray("assets").getJSONObject(0).put("digest", "sha256:$sum") })
                .put(release("0.2.0"))
                .put(release("0.2.0"))
        val next = requireNotNull(newest(list, version("0.1.0"), Source()))
        assertEquals(listOf("0.3.0", "0.2.0").map { News(it, "* **$it**\n### More\nNext") }, next.news)
        assertEquals(sum, next.sha256)
        assertEquals(6L, next.size)
        assertEquals(next, remembered(next.record(), version("0.1.0"), Source()))
        assertNull(remembered(next.record(), version("0.3.0"), Source()))
    }

    @Test
    fun `only GitHub over TLS and the lab on loopback are trusted`() {
        val source = Source()
        assertEquals("https://api.github.com/repos/115dkk/Coy/releases?per_page=30", source.list)
        assertTrue(source.allows("https://release-assets.githubusercontent.com/asset"))
        assertFalse(source.allows("http://github.com/asset"))
        assertFalse(source.allows("https://notgithub.com/asset"))
        assertFalse(source.allows("https://host.invalid@github.com/asset"))
        assertFalse(source.allows("http://127.0.0.1/asset"))
        assertFalse(Source("http://192.0.2.1/list").allows("http://192.0.2.1/asset"))
    }
}
