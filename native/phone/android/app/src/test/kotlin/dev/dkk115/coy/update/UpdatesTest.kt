package dev.dkk115.coy.update

import android.app.Application
import android.content.Intent
import android.content.pm.PackageInstaller
import android.provider.Settings
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.json.JSONArray
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.coroutines.CoroutineContext

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class)
class UpdatesTest {
    private val context get() = RuntimeEnvironment.getApplication()
    private val scope = CoroutineScope(Dispatchers.Unconfined)
    private val server = Server()
    private val packages = FakePackages()
    private var sight = true
    private var time = 100_000_000L
    private var calls = 0
    private var downloads = 0
    private var code = 200
    private var list = "[]"
    private var kept = true
    private val steps = mutableListOf<String>()
    private val installer =
        object : Installer {
            var id = 0
            override fun clean() {
                steps += "clean"
            }
            override fun stage(file: File): Int {
                assertEquals("abcdef", file.readText())
                steps += "stage"
                return ++id
            }
            override fun commit(id: Int) {
                steps += "commit $id"
            }
            override fun abandon(id: Int) {
                steps += "abandon $id"
            }
            override fun show(question: Intent) {
                steps += question.action.orEmpty()
            }
        }

    private val file get() = context.filesDir.resolve("update/coy-phone-0.2.0.apk")

    @Before
    fun serve() {
        server.reply = {
            if (it.requestURI.path == "/list" && it.requestHeaders.getFirst("User-Agent") == "Coy" &&
                it.requestHeaders.getFirst("Accept") == "application/vnd.github+json"
            ) {
                calls++
                it.send(code, list)
            } else {
                downloads++
                if (it.requestHeaders.getFirst("Range") == "bytes=3-") {
                    it.responseHeaders.add("Content-Range", "bytes 3-5/6")
                    it.send(206, "def")
                } else {
                    it.send(200, "abcdef")
                }
            }
        }
    }

    @After
    fun close() {
        scope.cancel()
        server.close()
    }

    private fun app(version: String = "0.1.0", source: Source = server.source) = Updates(
        context,
        scope,
        { sight },
        {
            steps += "keep"
            kept
        },
        source,
        packages,
        installer,
        Room { 100 },
        Clock { time },
        version,
        Dispatchers.Unconfined,
    )

    private fun listed(version: String = "0.2.0") = JSONArray().put(release(version, "${server.address}/apk")).toString()

    private fun found(): Updates {
        list = listed()
        return app().also {
            it.ask()
            assertTrue(it.state.value is Update.Found)
        }
    }

    @Test
    fun `a debug build needs a stand-in and automatic questions can be turned off`() {
        assertFalse(app(source = Source()).possible)
        val first = app()
        assertTrue(first.possible)
        assertTrue(first.looks.value)
        first.looks(false)
        val second = app()
        assertFalse(second.looks.value)
        second.seen()
        assertEquals(0, calls)
        second.ask()
        assertEquals(Update.Newest, second.state.value)
    }

    @Test
    fun `a day from the last answer or an hour from a failure unless the clock went back`() {
        val one = app()
        assertNull(one.asked.value)
        one.seen()
        val at = time
        assertEquals(at, one.asked.value)
        time += 86_399_999
        app().seen()
        assertEquals(1, calls)
        time++
        code = 429
        one.seen()
        assertEquals(2, calls)
        assertEquals(Update.Newest, one.state.value)
        assertEquals(at, one.asked.value)
        time += 3_599_999
        app().seen()
        assertEquals(2, calls)
        time++
        app().seen()
        assertEquals(3, calls)
        time--
        code = 200
        app().seen()
        assertEquals(4, calls)
        time--
        app().seen()
        assertEquals(5, calls)
        assertEquals(0, downloads)
    }

    @Test
    fun `an answer outlives the app`() {
        app().ask()
        val next = app()
        assertEquals(Update.Newest, next.state.value)
        assertEquals(time, next.asked.value)
    }

    @Test
    fun `a press goes on although the phone has ended the app while the leave was given`() {
        packages.leave = false
        found().take()
        val next = app()
        val offer = (next.state.value as Update.NeedsLeave).offer
        next.returned()
        assertEquals("without it nothing happens", 0, downloads)
        packages.leave = true
        next.returned()
        assertEquals(1, downloads)
        assertEquals(Update.Installing(offer), next.state.value)
        assertTrue("the press is spent", app().state.value !is Update.NeedsLeave)
    }

    @Test
    fun `a press of long ago is none any more`() {
        packages.leave = false
        found().take()
        time += 3_600_000
        packages.leave = true
        val next = app()
        next.returned()
        assertTrue(next.state.value is Update.Found)
        assertEquals(0, downloads)
    }

    @Test
    fun `a person hears of a failure unless there is an offer already`() {
        val one = app()
        for (status in listOf(403, 429, 404, 500, 200)) {
            list = "not a list"
            code = status
            one.ask()
            val why = if (status == 403 || status == 429) Unknown.Limited else Unknown.Unreadable
            assertEquals(Update.Unread(why), one.state.value)
        }
        assertNull(one.asked.value)
        list = listed()
        one.ask()
        val found = one.state.value as Update.Found
        code = 403
        one.ask()
        assertEquals(found, one.state.value)
        code = 200
        list = listed("0.1.1")
        one.ask()
        assertEquals(found, app().state.value)
        assertEquals(0, downloads)
    }

    @Test
    fun `a closed loopback port is offline`() {
        val source = Server().use { it.source }
        val one = app(source = source)
        one.seen()
        assertEquals(Update.Unasked, one.state.value)
        one.ask()
        assertEquals(Update.Unread(Unknown.Offline), one.state.value)
    }

    @Test
    fun `permission comes first and returning with it carries on exactly once`() {
        val one = found()
        packages.leave = false
        one.take()
        one.returned()
        assertTrue(one.state.value is Update.NeedsLeave)
        assertEquals(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, one.leave().action)
        assertEquals("package:${context.packageName}", one.leave().dataString)
        assertEquals(0, downloads)
        packages.leave = true
        one.returned()
        one.returned()
        assertTrue(one.state.value is Update.Installing)
        assertEquals(1, downloads)
        assertEquals(listOf("clean", "stage", "keep", "commit 1"), steps)
    }

    @Test
    fun `stop leaves the first bytes and only another press requests a range`() = runBlocking {
        val offer = (found().state.value as Update.Found).offer
        val go = CountDownLatch(1)
        val ranges = mutableListOf<String?>()
        server.reply = {
            val range = it.requestHeaders.getFirst("Range")
            ranges += range
            if (range == null) {
                it.sendResponseHeaders(200, 6)
                it.responseBody.write("abc".toByteArray())
                it.responseBody.flush()
                go.await(5, TimeUnit.SECONDS)
            } else {
                it.responseHeaders.add("Content-Range", "bytes 3-5/6")
                it.send(206, "def")
            }
        }
        val one = Updates(context, scope, { false }, { true }, server.source, packages, installer, Room { 100 }, version = "0.1.0")
        one.take()
        withTimeout(10_000) {
            while (file.length() != 3L) delay(10)
            // It presses in the very moment in which the stop shows, before anything else goes on.
            val atOnce =
                object : CoroutineDispatcher() {
                    override fun dispatch(context: CoroutineContext, block: Runnable) = block.run()
                }
            val again =
                launch(atOnce) {
                    assertEquals(Update.Found(offer), one.state.first { it is Update.Found })
                    assertEquals("abc", file.readText())
                    one.take()
                }
            one.stop()
            go.countDown()
            again.join()
            one.state.first { it is Update.Ready }
        }
        assertEquals(listOf(null, "bytes=3-"), ranges)
        assertEquals("abcdef", file.readText())
    }

    @Test
    fun `a failed save prevents the commit`() {
        val one = found()
        kept = false
        one.take()
        assertEquals(Trouble.NoRoom, (one.state.value as Update.Found).trouble)
        assertEquals(listOf("clean", "stage", "keep", "abandon 1"), steps)
    }

    @Test
    fun `only this session can ask a question and only while in sight`() {
        val one = found()
        val offer = (one.state.value as Update.Found).offer
        one.take()
        one.answer(2, PackageInstaller.STATUS_FAILURE, null)
        one.answer(2, PackageInstaller.STATUS_PENDING_USER_ACTION, Intent("wrong"))
        assertEquals(Update.Installing(offer), one.state.value)
        assertEquals("commit 1", steps.last())
        one.answer(1, PackageInstaller.STATUS_PENDING_USER_ACTION, Intent("question"))
        assertEquals("question", steps.last())
        one.answer(1, PackageInstaller.STATUS_FAILURE_ABORTED, null)
        assertEquals(Update.Ready(offer), one.state.value)
        one.take()
        sight = false
        one.answer(2, PackageInstaller.STATUS_PENDING_USER_ACTION, Intent("wrong"))
        assertEquals(Update.Ready(offer), one.state.value)
        assertEquals("abandon 2", steps.last())
        assertFalse("wrong" in steps)
        assertEquals(1, downloads)
    }

    @Test
    fun `the installer gives a reason and another press tries again`() {
        val one = found()
        val offer = (one.state.value as Update.Found).offer
        val answers =
            mapOf(
                PackageInstaller.STATUS_FAILURE_CONFLICT to Trouble.OtherKey,
                PackageInstaller.STATUS_FAILURE_INCOMPATIBLE to Trouble.Incompatible,
                PackageInstaller.STATUS_FAILURE_INVALID to Trouble.Incompatible,
                PackageInstaller.STATUS_FAILURE_STORAGE to Trouble.NoRoom,
                PackageInstaller.STATUS_FAILURE_BLOCKED to Trouble.Refused,
                PackageInstaller.STATUS_FAILURE_TIMEOUT to Trouble.Refused,
                PackageInstaller.STATUS_FAILURE to Trouble.Refused,
                99 to Trouble.Refused,
            )
        for ((status, trouble) in answers) {
            one.take()
            one.answer(installer.id, status, null)
            assertEquals(Update.Found(offer, trouble), one.state.value)
        }
        assertNull(app("0.2.0").replaced())
    }

    @Test
    fun `a restart keeps a part or verifies a whole file but never starts the download or installer`() {
        val offer = (found().state.value as Update.Found).offer
        file.parentFile!!.mkdirs()
        file.writeText("abc")
        val next = app()
        assertEquals(Update.Found(offer), next.state.value)
        assertEquals(0, downloads)
        sight = false
        next.take()
        assertEquals(Update.Ready(offer), next.state.value)
        assertEquals("abcdef", file.readText())
        sight = true
        val again = app()
        assertEquals(Update.Ready(offer), again.state.value)
        assertEquals(1, downloads)
        assertEquals(0, installer.id)
        list = listed("0.3.0")
        again.ask()
        assertEquals("0.3.0", (again.state.value as Update.Found).offer.version)
        assertFalse(file.exists())
    }

    @Test
    fun `the new process needs the receipt but not the success callback`() {
        found().take()
        val next = app("0.2.0")
        assertEquals("0.2.0", next.replaced())
        assertFalse(file.exists())
        assertEquals("the answer that offered it still holds", Update.Newest, next.state.value)
        val later = app("0.2.0")
        assertEquals("0.2.0", later.arrived.value)
        later.arrivalSeen()
        assertNull(app("0.2.0").arrived.value)
        assertNull(app("0.3.0").replaced())
    }

    @Test
    fun `success leaves the receipt for the replacement broadcast only for that version`() {
        val one = found()
        one.take()
        one.answer(1, PackageInstaller.STATUS_SUCCESS, null)
        one.answer(1, PackageInstaller.STATUS_FAILURE, null)
        assertTrue(one.state.value is Update.Installing)
        assertNull(app("0.3.0").replaced())
    }
}
