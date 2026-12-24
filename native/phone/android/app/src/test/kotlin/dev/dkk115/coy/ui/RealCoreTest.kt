package dev.dkk115.coy.ui

import android.Manifest
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.Looper
import android.provider.MediaStore
import androidx.compose.ui.test.click
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.ExperimentalRoborazziApi
import com.github.takahirom.roborazzi.captureScreenRoboImage
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.core.FakeMediaStore
import dev.dkk115.coy.core.FakeSource
import dev.dkk115.coy.core.LocalNetwork
import dev.dkk115.coy.core.Pairing
import dev.dkk115.coy.core.Ways
import dev.dkk115.coy.core.phoneSettings
import dev.dkk115.coy.model.Content
import dev.dkk115.coy.model.End
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.Stage
import dev.dkk115.coy.store.Destination
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowLog
import org.robolectric.shadows.ShadowNetworkCapabilities
import org.robolectric.shadows.ShadowSystemClock
import java.io.File
import java.time.Duration
import kotlin.random.Random

/**
 * The whole app over the Rust library and a core that runs, as `scripts/phone/app-with-core.mjs` starts them. Without those it is skipped. The
 * library is the one for this machine: what only Android's own can show stays for a device.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "ko-rKR-w412dp-h915dp-night-xhdpi")
class RealCoreTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private val app get() = ApplicationProvider.getApplicationContext<CoyApp>()
    private var taken = 0

    @get:Rule val folder = TemporaryFolder()

    private fun overLoopback() {
        assumeTrue("the core is one to be paired", System.getProperty("coy.pairing") == null)
        val (port, token, version) = System.getProperty("coy.core").orEmpty().split(' ').also { assumeTrue("no core runs", it.size == 3) }
        rule.runOnUiThread { app.cores.add("pc", "회사 PC", way = Ways.loopback("pc", "회사 PC", port.toInt(), token, version, phoneSettings(app, version))) }
    }

    private fun settle() {
        shadowOf(Looper.getMainLooper()).idle()
        rule.waitForIdle()
    }

    private fun until(what: String, there: () -> Boolean) {
        val end = System.nanoTime() + 60_000_000_000
        while (!there()) {
            if (System.nanoTime() > end) {
                picture("without-$what".replace(' ', '-'))
                fail("$what did not come; sent: ${app.outbox.all.value}; noted: ${ShadowLog.getLogsForTag("Coy").map { it.msg }}")
            }
            Thread.sleep(20)
            ShadowSystemClock.advanceBy(Duration.ofMillis(20))
            settle()
        }
    }

    private fun shows(text: String) = rule.onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty()

    @OptIn(ExperimentalRoborazziApi::class)
    private fun picture(name: String) {
        settle()
        System.getProperty("coy.pictures")?.let { captureScreenRoboImage(File(it, "real-${++taken}-$name.png").path) }
    }

    /** Where the script and this test meet: the code, the digits, the verdict and the end lie there as files. */
    private val meeting by lazy { File(System.getProperty("coy.pairing").orEmpty()) }

    private fun word(name: String) = File(meeting, name).takeIf { it.exists() }?.readText()?.trim().orEmpty()

    private fun pair() {
        assumeTrue("no core to be paired with", System.getProperty("coy.pairing") != null)
        shadowOf(app).grantPermissions(Manifest.permission.CAMERA, LocalNetwork.PERMISSION, Manifest.permission.POST_NOTIFICATIONS)
        rule.runOnUiThread { app.network.look() }
        settle()
        rule.onNodeWithText("컴퓨터 연결").performClick()
        settle()
        until("the code") { word("invitation").isNotEmpty() }
        rule.runOnUiThread { app.pairer.read(word("invitation")) }
        until("the digits") { app.pairer.state.value is Pairing.Comparing && word("digits").isNotEmpty() }
        picture("digits")
        assertEquals("both show the same", word("digits"), (app.pairer.state.value as Pairing.Comparing).code)
        File(meeting, "verdict").writeText("matches")
        until("the connection") { app.pairer.state.value is Pairing.Done }
        picture("paired")
        rule.onNodeWithText("시작하기").performClick()
        settle()
    }

    @Test
    fun `a computer is paired, worked with, and throws the phone out`() {
        val shared = Robolectric.setupContentProvider(FakeMediaStore::class.java, MediaStore.AUTHORITY).also { it.disk = folder.root }
        Robolectric.setupContentProvider(FakeSource::class.java, FakeSource.AUTHORITY)
        pair()
        converse()
        receive(shared)
        send()
        File(meeting, "remove").writeText("now")
        until("the end") { app.cores.computers.value.single().link == Link.Ended(End.Removed) }
        assertTrue("wherever the person is", shows("이 휴대폰을 제거했습니다"))
        repeat(3) { rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() } }
        settle()
        picture("removed")
        assertTrue("and the list has the way back", shows("컴퓨터 연결"))
        rule.runOnUiThread { app.computers.remove(app.cores.computers.value.single().id) }
        until("the first page") { shows("컴퓨터의 Coy를 휴대폰에서") }
    }

    /** A file of this many megabytes, no two of which are alike. */
    private fun made(name: String, megabytes: Int) = File(meeting, name).also { it.writeBytes(Random(name.hashCode()).nextBytes(megabytes shl 20)) }

    private fun files() = app.porter.passing.value.files.values.flatMap { it.all }

    /** The computer sends a film while the phone is on mobile data. */
    private fun receive(shared: FakeMediaStore) {
        val manager = app.getSystemService(ConnectivityManager::class.java)
        val mobile = ShadowNetworkCapabilities.newInstance().also { shadowOf(it).addTransportType(NetworkCapabilities.TRANSPORT_CELLULAR) }
        shadowOf(manager).networkCallbacks.forEach { it.onCapabilitiesChanged(checkNotNull(manager.activeNetwork), mobile) }
        val film = made("film.mp4", 24)
        File(meeting, "send").writeText(film.path)
        until("the offer") { files().any { it.stage == Stage.Offered } }
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        until("the question") { shows("모바일 데이터로 받을까요?") }
        picture("file-asked")
        ShadowSystemClock.advanceBy(Duration.ofSeconds(1))
        settle()
        assertTrue("nothing came before the answer", shared.entries.isEmpty())
        rule.onNodeWithText("받기").performTouchInput { click() }
        until("the file") { files().single().stage == Stage.Done }
        assertEquals(listOf("Download/Coy/film.mp4"), shared.shown())
        assertTrue("it is the same", shared.entries.values.single().file.readBytes().contentEquals(film.readBytes()))
        assertTrue("nothing is left of the way there", app.filesDir.resolve("files/places").list().orEmpty().isEmpty())
    }

    /** A recording is shared into the conversation with a word, which goes when the recording is there. */
    private fun send() {
        val ref = app.cores.computers.value.single().sessions.single().ref
        rule.runOnUiThread { app.cores.follow(ref) }
        // One of this name lies there already.
        for ((time, name) in listOf("voice.m4a", "voice (2).m4a").withIndex()) {
            val voice = made("voice.m4a", 3 + time)
            rule.runOnUiThread {
                app.send(
                    Destination(ref.computer, ref),
                    listOf(FakeSource.of(voice)),
                    emptyMap(),
                    "$time 받아 적어 주세요",
                    share = true,
                    // The phone is on mobile data, and the sheet says so.
                    metered = true,
                )
            }
            until("the recording there") { word("landed").endsWith(name) }
            assertTrue("it is the same", File(word("landed")).readBytes().contentEquals(voice.readBytes()))
            val told = "$time 받아 적어 주세요\n\n`./$name`"
            until("the message") { app.cores.conversation(ref).value.rows.any { (it.content as? Content.Person)?.text == told } }
        }
        until("nothing kept of what has gone") { app.sources.copied().isEmpty() }
        rule.onNodeWithContentDescription("설정").performClick()
        settle()
        rule.onNodeWithText(app.cores.computers.value.single().name).performClick()
        settle()
        rule.onNodeWithText("주고받은 파일 보기").performClick()
        settle()
        assertTrue(shows("voice (2).m4a") && shows("film.mp4"))
        picture("files")
        rule.runOnUiThread { app.cores.leave(ref) }
    }

    @Test
    fun `a task is started, allowed, answered and gone on with`() {
        overLoopback()
        converse()
        rule.runOnUiThread { app.cores.remove("pc") }
        settle()
        assertTrue(app.cores.computers.value.isEmpty())
    }

    private fun converse() {
        until("the computer") { app.cores.computers.value.single().run { there && known } }
        picture("home")
        rule.onNodeWithContentDescription("새 작업").performClick()
        settle()
        rule.onNode(hasSetTextAction()).performTextInput("Build it 만들어 주세요")
        settle()
        rule.onNodeWithText("시작").performClick()
        until("the request") { shows("허용") }
        picture("asked")
        ShadowSystemClock.advanceBy(Duration.ofSeconds(1))
        settle()
        rule.onNodeWithText("허용").performTouchInput { click() }
        until("the answer") { shows("조각 59") }
        until("the end of the turn") { app.cores.computers.value.single().sessions.single().run { !working && waitsFor == null } }
        assertEquals("its card is gone", 0, rule.onAllNodesWithText("허용").fetchSemanticsNodes().size)
        picture("answered")

        rule.onNode(hasSetTextAction()).performTextInput("고맙습니다. 이어서 해 주세요.")
        settle()
        rule.onNodeWithContentDescription("보내기").performClick()
        val ref = app.cores.computers.value.single().sessions.single().ref
        until("the second end") { app.cores.conversation(ref).value.rows.count { it.content is Content.TurnEnd } == 2 }
        until("nothing left to be sent") { app.outbox.all.value.isEmpty() }
        assertEquals("the message is there once", 1, rule.onAllNodesWithText("고맙습니다. 이어서 해 주세요.").fetchSemanticsNodes().size)
        picture("gone-on")
    }
}
