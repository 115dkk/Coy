package dev.dkk115.coy.ui

import android.Manifest
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.Looper
import android.provider.MediaStore
import androidx.activity.ComponentDialog
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.click
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isSelectable
import androidx.compose.ui.test.isToggleable
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performFirstLinkClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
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
import dev.dkk115.coy.model.Asks
import dev.dkk115.coy.model.Content
import dev.dkk115.coy.model.End
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.RequestRef
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.SideState
import dev.dkk115.coy.model.Stage
import dev.dkk115.coy.store.Destination
import dev.dkk115.coy.store.Inside
import dev.dkk115.coy.store.Slot
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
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
import org.robolectric.shadows.ShadowDialog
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
            // What waits for a moment on the screen has a clock of its own.
            rule.mainClock.advanceTimeBy(20)
            settle()
        }
    }

    private fun shows(text: String) = rule.onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty()

    @OptIn(ExperimentalRoborazziApi::class)
    private fun picture(name: String) {
        settle()
        System.getProperty("coy.pictures")?.let { captureScreenRoboImage(File(it, "real-${++taken}-$name.png").path) }
    }

    /** Where the script and this test meet: the code, the digits and the end lie there as files. */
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
        until("the digits") { app.pairer.state.value is Pairing.Comparing && word("asked").isNotEmpty() }
        picture("digits")
        // Written whole at once: the other side looks for it all the time.
        val typed = File(meeting, "typed.new").also { it.writeText((app.pairer.state.value as Pairing.Comparing).code) }
        check(typed.renameTo(File(meeting, "typed")))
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
        fromTheAgent(shared)
        send()
        // From the files of the computer to the first page.
        repeat(3) { rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() } }
        until("the first page") { offers("새 작업") }
        read()
        change()
        begin()
        File(meeting, "remove").writeText("now")
        until("the end") { app.cores.computers.value.single().link == Link.Ended(End.Removed) }
        assertTrue("wherever the person is", shows("이 휴대폰을 제거했습니다"))
        // From the conversation by way of the search, which led there.
        repeat(2) {
            rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
            settle()
        }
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

    /** The agent sends one with its own tool, and its card in the conversation asks, follows it and leads to it. */
    private fun fromTheAgent(shared: FakeMediaStore) {
        val report = made("report.pdf", 5)
        val ref = app.cores.computers.value.single().sessions.single().ref
        rule.runOnUiThread { app.going.value = Place.Talk(ref) }
        until("the conversation") { rule.onAllNodes(hasSetTextAction()).fetchSemanticsNodes().isNotEmpty() }
        rule.onNode(hasSetTextAction()).performTextInput("Send it 휴대폰으로 보내 주세요")
        settle()
        rule.onNodeWithContentDescription("보내기").performClick()
        // The hook asks about the tool, and then about each file as about one that is to be read.
        val asked = LinkedHashMap<RequestRef, String>()
        until("the card's question") {
            val request = app.cores.computers.value.single().requests.firstOrNull()
            if (request != null && request.ref !in asked && rule.onAllNodesWithText("허용").fetchSemanticsNodes().isNotEmpty()) {
                picture("agent-asks")
                val about = request.asks as Asks.Leave
                assertTrue("the person sees what about", about.target.orEmpty().lines().all { it.startsWith("/") && shows(it) })
                ShadowSystemClock.advanceBy(Duration.ofSeconds(1))
                settle()
                rule.onNodeWithText("허용").performTouchInput { click() }
                asked[request.ref] = about.tool
            }
            shows("모바일 데이터로 받을까요?")
        }
        assertEquals("the tool, and each file", listOf("send_to_phone", "read", "read"), asked.values.toList())
        until("the end of the turn") { !app.cores.computers.value.single().sessions.single().working }
        rule.onNodeWithText("모바일 데이터로 받을까요?").performScrollTo()
        picture("card-asks")
        ShadowSystemClock.advanceBy(Duration.ofSeconds(1))
        settle()
        rule.onNodeWithText("받기").performTouchInput { click() }
        until("the file on its card") { shows("파일 열기") }
        assertTrue("the other one was never offered", shows("gone.txt") && files().none { it.name == "gone.txt" })
        picture("card-done")
        val landed = shared.entries.values.single { it.file.length() == report.length() }.file
        assertTrue("it is the same", landed.readBytes().contentEquals(report.readBytes()))

        rule.onNodeWithContentDescription("컨텍스트", substring = true).performClick()
        until("the sheet") { shows("컨텍스트 사용량") }
        picture("usage")
        // Another size of the context, and the one it had: the core says of each that it goes on with it.
        val use = { checkNotNull(app.cores.conversation(ref).value.about?.use) }
        until("the sizes") { use().sizes.size > 1 }
        val had = use().sizes.single { it.chosen }
        for (size in listOf(use().sizes.first { !it.chosen }, had)) {
            // What is used of it stands there as well: "124k / 200k".
            val line = hasText(size.said, substring = true) and isSelectable()
            if (rule.onAllNodes(line).fetchSemanticsNodes().isEmpty()) rule.onNodeWithText("컨텍스트 사용량").performClick()
            settle()
            rule.onNode(line).performClick()
            settle()
            if (use().sizes.single { it.tokens == size.tokens }.tight) {
                picture("size-warned")
                ShadowSystemClock.advanceBy(Duration.ofSeconds(1))
                settle()
                rule.onNodeWithText("${size.said} 사용").performScrollTo().performClick()
            }
            until("the size ${size.said}") { use().sizes.single { it.chosen }.tokens == size.tokens }
            assertEquals(size.said.takeIf { size != had }, use().next)
        }
        repeat(2) { rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() } }
        until("the list") { rule.onAllNodesWithContentDescription("설정").fetchSemanticsNodes().isNotEmpty() }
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

    /** A new task has a file and a picture with it. The file lies in its folder before its first message comes, which has the picture inside. */
    private fun begin() {
        val computer = { app.cores.computers.value.single() }
        val before = computer().sessions.map { it.ref }
        val plan = made("plan.txt", 2)
        val picked = { app.attaching.all.value[Slot.Task].orEmpty().firstNotNullOfOrNull { it.inside } }
        val photo = File(meeting, "still.png").also { it.writeBytes(checkNotNull(javaClass.getResourceAsStream("/pictures/still.png")).readBytes()) }
        rule.runOnUiThread {
            app.attaching.files(Slot.Task, listOf(FakeSource.of(plan)), metered = true)
            app.attaching.pictures(Slot.Task, listOf(FakeSource.of(photo)))
        }
        until("both in the field") { rule.onAllNodesWithText("plan.txt").fetchSemanticsNodes().isNotEmpty() && picked()?.state == Inside.State.Ready }
        name()
        rule.onNodeWithContentDescription("새 작업").performTextInput("살펴봐 주세요")
        settle()
        choose()
        picture("task-with-files")
        rule.onNodeWithContentDescription("시작").performClick()
        until("the plan there") { word("landed").endsWith("plan.txt") }
        assertTrue("it is the same", File(word("landed")).readBytes().contentEquals(plan.readBytes()))
        until("the new task") { computer().sessions.size > before.size }
        val ref = (computer().sessions.map { it.ref } - before.toSet()).single()
        val first = { app.cores.conversation(ref).value.rows.firstNotNullOfOrNull { it.content as? Content.Person } }
        until("its first message") { first() != null }
        assertEquals("살펴봐 주세요\n\n`./plan.txt`", first()?.text)
        assertEquals("the picture is in it, the file is not", 1, first()?.attached?.size)
        until("nothing of it left to be sent") { app.outbox.all.value.none { it.task || it.ref == ref } }
        val title = first()?.text?.lines()?.first()
        until("its name, which is of the words alone") { computer().sessions.single { it.ref == ref }.title == title }
        assertEquals("it was started once", before.size + 1, computer().sessions.size)
        val about = { app.cores.conversation(ref).value.about }
        assertEquals("the computer has it on the chosen model", "other", about()?.model?.model)
        assertEquals("with ultracode", true, about()?.ultracode)
        picture("task-begun")
        until("the end of the turn") { about()?.working == false && app.outbox.all.value.none { it.ref == ref } }
        rule.onNodeWithContentDescription("더 보기").performClick()
        settle()
        rule.onNodeWithText("이름 바꾸기").performClick()
        settle()
        rule.onAllNodes(hasSetTextAction()).onLast().performTextReplacement("계획 검토")
        rule.onNodeWithText("저장").performClick()
        until("its new name") { computer().sessions.single { it.ref == ref }.title == "계획 검토" }
        rule.onNodeWithContentDescription("더 보기").performClick()
        settle()
        // The turn's end is known a moment before the screen is drawn with it.
        until("the menu with all in it") { rule.onAllNodesWithText("보관").fetchSemanticsNodes().isNotEmpty() }
        rule.onNodeWithText("보관").performClick()
        until("the list without it") { shows("실행 취소") && computer().sessions.none { it.ref == ref } }
        picture("archived")
        find(ref)
    }

    /** It stands among the archived ones, and what was said in it leads there too. Opened, it is in the list again. */
    private fun find(ref: SessionRef) {
        rule.onNodeWithContentDescription("대화 검색").performClick()
        until("the archived one") { shows("보관한 대화") && shows("계획 검토") }
        picture("archive")
        rule.onAllNodes(hasSetTextAction()).onLast().performTextInput("검토 계")
        until("it by its title") { shows("계획 검토") && shows("보관됨") }
        picture("title")
        rule.onAllNodes(hasSetTextAction()).onLast().performTextReplacement("살펴봐")
        until("no title with that") { !shows("계획 검토") }
        rule.onNodeWithText("대화 내용에서 검색").performClick()
        until("what was said") { app.finder.all.value.run { words != null && !asking } }
        picture("said")
        rule.onAllNodes(hasSetTextAction()).onLast().performTextReplacement("")
        until("the archived one again") { shows("계획 검토") }
        rule.onNodeWithText("계획 검토").performClick()
        until("the list with it") { app.cores.computers.value.single().sessions.any { it.ref == ref } }
    }

    private fun offers(says: String) = rule.onAllNodesWithContentDescription(says, substring = true).fetchSemanticsNodes().isNotEmpty()

    /** A file of the project and a skill are named in the text, and another folder has other files. */
    private fun name() {
        val text = { app.drafts.task().text.toString() }
        rule.onNodeWithContentDescription("새 작업").performClick()
        folder("work")
        rule.onNodeWithContentDescription("새 작업").performTextInput("@설")
        until("the file") { shows("설계 문서.md") }
        picture("names-file")
        rule.onNodeWithText("설계 문서.md").performClick()
        settle()
        assertEquals("@\"docs/설계 문서.md\" ", text())
        rule.onNodeWithContentDescription("새 작업").performTextInput("\$pd")
        until("the skills") { rule.onAllNodesWithText("pdf").fetchSemanticsNodes().isNotEmpty() }
        picture("names-skill")
        rule.onNodeWithText("pdf").performClick()
        settle()
        assertEquals("@\"docs/설계 문서.md\" \$pdf ", text())
        rule.onNodeWithContentDescription("새 작업").performTextReplacement("")
        folder("프로젝트 없음")
    }

    private fun folder(name: String) {
        until("the choice of a folder") { rule.onAllNodesWithContentDescription("작업할 폴더", substring = true).fetchSemanticsNodes().isNotEmpty() }
        rule.onAllNodesWithContentDescription("작업할 폴더", substring = true).onFirst().performClick()
        until("the folders") { rule.onAllNodesWithText(name).fetchSemanticsNodes().isNotEmpty() }
        rule.onAllNodesWithText(name).onLast().performClick()
        settle()
    }

    /** The agent changes a file of the project. The person sees which lines, in the turn and in the project, and takes the turn's back. */
    private fun change() {
        rule.onNodeWithContentDescription("새 작업").performClick()
        folder("work")
        rule.onNodeWithContentDescription("새 작업").performTextInput("Write it 고쳐 주세요")
        settle()
        rule.onNodeWithContentDescription("시작").performClick()
        until("the request") { shows("허용") }
        picture("change-asked")
        ShadowSystemClock.advanceBy(Duration.ofSeconds(1))
        settle()
        rule.onNodeWithText("허용").performTouchInput { click() }
        until("the end of the turn") { shows("1개 파일 변경됨") }
        rule.onNodeWithText("1개 파일 변경됨").performScrollTo().performClick()
        until("the file") { shows("설계 문서.md") }
        rule.onNodeWithText("설계 문서.md").performClick()
        until("its lines") { shows("# 새 설계") }
        picture("changes-turn")
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        until("the conversation") { offers("더 보기") }
        rule.onNodeWithContentDescription("더 보기").performClick()
        settle()
        rule.onNodeWithText("변경 사항").performClick()
        until("the project") { shows("main") && shows("설계 문서.md") }
        rule.onNodeWithText("설계 문서.md").performClick()
        until("its lines there") { shows("# 새 설계") }
        picture("changes-project")
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        settle()
        rule.onNodeWithText("1개 파일 변경됨").performScrollTo().performClick()
        settle()
        rule.onNodeWithText("되돌리기").performClick()
        until("the way there again") { shows("다시 적용") }
        picture("changes-undone")
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        settle()
        rule.onNodeWithContentDescription("더 보기").performClick()
        settle()
        rule.onNodeWithText("변경 사항").performClick()
        until("nothing that is left of it") { shows("변경 사항 없음") }
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        settle()
        goBack()
        aim()
        // From the new conversation to the one that it came from, and from there to the list.
        repeat(2) {
            rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
            settle()
        }
        until("the list again") { rule.onAllNodesWithContentDescription("설정").fetchSemanticsNodes().isNotEmpty() }
    }

    /** The message is written once more, and the file changed again. Then the conversation goes back to it with the file, and goes on in a new one. */
    private fun goBack() {
        val words = "Write it 고쳐 주세요"
        val ref = (app.going.value as? Place.Talk)?.ref ?: app.cores.computers.value.single().sessions.maxBy { it.activeAt }.ref
        val field = { app.drafts.message(ref) }
        val said = { app.cores.conversation(ref).value.rows.count { (it.content as? Content.Person)?.text == words } }
        writeAgain(words) { said() == 2 }
        // The list of sessions knows of the end first. What still arrives in the conversation moves the message away from under the finger.
        until("the last line of the turn") { (app.cores.conversation(ref).value.rows.lastOrNull()?.content as? Content.TurnEnd)?.changes != null }
        rule.onAllNodesWithText(words).onLast().performScrollTo().performClick()
        until("what can be done with it") { shows("메시지 수정") }
        rule.onNodeWithText("메시지 수정").performClick()
        until("the question") { shows("파일까지 되돌리기") }
        picture("back-asked")
        assertTrue("it says which file", shows("설계 문서.md"))
        rule.onNodeWithText("파일까지 되돌리기").performClick()
        until("the words in the field") { field().text.toString() == words && said() == 1 }
        picture("back-gone")
        rule.onNode(hasText(words) and hasClickAction() and hasSetTextAction().not()).performScrollTo().performClick()
        until("what can be done with the first") { shows("여기서부터 새 작업으로 이어가기") }
        rule.onNodeWithText("여기서부터 새 작업으로 이어가기").performClick()
        until("the new one") { app.cores.computers.value.single().sessions.any { it.ref != ref && app.drafts.message(it.ref).text.toString() == words } }
        settle()
        assertEquals("the other one stays as it is", 1, said())
        picture("branched")
    }

    private fun writeAgain(words: String, there: () -> Boolean) {
        rule.onNode(hasSetTextAction()).performTextInput(words)
        settle()
        rule.onNodeWithContentDescription("보내기").performClick()
        until("the message") { there() }
        until("the request") { shows("허용") }
        ShadowSystemClock.advanceBy(Duration.ofSeconds(1))
        settle()
        rule.onNodeWithText("허용").performTouchInput { click() }
        until("the end of the turn") { app.cores.computers.value.single().sessions.none { it.working } }
        settle()
    }

    /** It works towards a goal, turn after turn, until the person has it rest. */
    private fun aim() {
        rule.onNodeWithContentDescription("더 보기").performClick()
        settle()
        rule.onNodeWithText("목표 설정").performClick()
        settle()
        rule.onAllNodes(hasSetTextAction()).onLast().performTextInput("모든 조각이 맞습니다")
        settle()
        picture("goal-form")
        rule.onNodeWithText("목표 시작").performScrollTo().performClick()
        until("its line") { shows("모든 조각이 맞습니다") && shows("진행 중") }
        picture("goal-goes")
        rule.onNodeWithText("모든 조각이 맞습니다", substring = true).performClick()
        until("its sheet") { shows("일시 중지") }
        rule.onNodeWithText("일시 중지").performClick()
        until("that it rests") { shows("일시 중지됨") }
        picture("goal-paused")
        rule.onAllNodesWithText("목표 끝내기").onLast().performClick()
        settle()
        rule.onAllNodesWithText("목표 끝내기").onLast().performClick()
        until("none") { !shows("모든 조각이 맞습니다") }
        until("the end of its turns") { app.cores.computers.value.single().sessions.none { it.working } }
    }

    /** The other model of the provider, and ultracode. */
    private fun choose() {
        until("the model") { offers("사용할 모델") }
        rule.onAllNodesWithContentDescription("사용할 모델", substring = true).onFirst().performClick()
        until("the models") { shows("울트라코드") && shows("other") }
        rule.onNode(hasText("울트라코드", substring = true) and isToggleable()).performClick()
        settle()
        picture("models")
        rule.onAllNodesWithText("other").onLast().performClick()
        until("the choice") { offers("사용할 모델, other") && offers("사용할 모델, 울트라코드") }
        until("what a task begins with on it") { offers("예상 시작 컨텍스트") }
    }

    @Test
    fun `a task is started, allowed, answered and gone on with`() {
        overLoopback()
        converse()
        switchHooks()
        read()
        rule.runOnUiThread { app.cores.remove("pc") }
        settle()
        assertTrue(app.cores.computers.value.isEmpty())
    }

    private fun back() {
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        settle()
    }

    private fun hook(heard: String) = rule.onNodeWithContentDescription(heard, substring = true)

    /** The agent runs its command in a new task: with a word before that where the person's hook [asks]. */
    private fun build(asks: Boolean) {
        val before = app.cores.computers.value.single().sessions.map { it.ref }.toSet()
        rule.runOnUiThread { app.going.value = Place.Home }
        until("the first page") { offers("새 작업") }
        rule.onNodeWithContentDescription("새 작업").performTextInput("Build it 다시 만들어 주세요")
        settle()
        rule.onNodeWithContentDescription("시작").performClick()
        val session = { app.cores.computers.value.single().sessions.singleOrNull { it.ref !in before } }
        val asked = { app.cores.computers.value.single().requests.isNotEmpty() }
        if (asks) {
            until("the request") { asked() && shows("허용") }
            picture("hooks-ask-again")
            ShadowSystemClock.advanceBy(Duration.ofSeconds(1))
            settle()
            rule.onNodeWithText("허용").performTouchInput { click() }
        }
        until("the end of the turn, asks: $asks") {
            assertTrue("nobody is asked now", asks || !asked())
            session()?.let { one -> app.cores.conversation(one.ref).value.rows.any { it.content is Content.TurnEnd } } == true
        }
    }

    private fun hooks() {
        rule.runOnUiThread { app.going.value = Place.Hooks("pc") }
        until("the page of the hooks") { shows("직접 추가한 훅") && offers(OWN_HOOK) }
    }

    /**
     * The hooks of the computer are found in its settings. The person answers for a folder, stops one hook and then all of them, and each time the
     * next task tells whether the computer goes by it.
     */
    private fun switchHooks() {
        val runs = "훅 실행"
        rule.runOnUiThread { app.going.value = Place.Config("pc", "") }
        until("how they stand") { shows("훅 1개") }
        rule.onNodeWithText("훅 1개").performScrollTo()
        picture("hooks-entry")
        rule.onNodeWithText("훅 1개").performClick()
        until("the hook of the person") { offers(OWN_HOOK) }
        hook(OWN_HOOK).assertIsOn()
        rule.onNodeWithText("프로젝트 선택").performClick()
        until("the projects") { rule.onAllNodesWithText("work").fetchSemanticsNodes().isNotEmpty() }
        rule.onAllNodesWithText("work").onLast().performClick()
        until("the question about the folder") { shows("선택하지 않음") && offers(FOLDER_HOOK) }
        picture("hooks-unanswered")
        rule.onNodeWithText("실행").performClick()
        until("the answer") { shows("다시 묻기") && !shows("선택하지 않음") }
        picture("hooks-answered")

        hook(OWN_HOOK).performClick()
        until("that one off") { !isOn(OWN_HOOK) }
        picture("hooks-one-off")
        build(asks = false)
        hooks()
        hook(OWN_HOOK).assertIsOff().performClick()
        until("it on again") { isOn(OWN_HOOK) }
        build(asks = true)

        hooks()
        rule.onNode(hasText(runs) and isToggleable()).performClick()
        until("all of them off") { shows("모든 훅이 꺼져 있습니다.") }
        hook(OWN_HOOK).assertIsOn().assertIsNotEnabled()
        picture("hooks-all-off")
        build(asks = false)
        hooks()
        rule.onNode(hasText(runs) and isToggleable()).performClick()
        until("them on again") { !shows("모든 훅이 꺼져 있습니다.") }

        // Asked again, the folder waits, and a new task there brings the question.
        rule.onNodeWithText("프로젝트 선택").performClick()
        until("the projects") { rule.onAllNodesWithText("work").fetchSemanticsNodes().isNotEmpty() }
        rule.onAllNodesWithText("work").onLast().performClick()
        until("the answer from before") { shows("다시 묻기") }
        rule.onNodeWithText("다시 묻기").performClick()
        until("no answer") { shows("선택하지 않음") }
        back()
        until("the first page") { offers("새 작업") }
        rule.onNodeWithContentDescription("새 작업").performClick()
        folder("work")
        until("the card") { shows("이 폴더의 훅 실행") }
        picture("hooks-card")
        ShadowSystemClock.advanceBy(Duration.ofSeconds(1))
        settle()
        rule.onNodeWithText("실행 안 함").performTouchInput { click() }
        until("the card gone") { !shows("이 폴더의 훅 실행") }
        folder("프로젝트 없음")
        folder("work")
        repeat(20) {
            Thread.sleep(20)
            settle()
        }
        assertFalse("the computer keeps the no", shows("이 폴더의 훅 실행"))
    }

    /** The agent names two files of the project, and a press on each of them shows it as the computer has it. */
    private fun read() {
        rule.runOnUiThread { app.going.value = Place.Home }
        until("the first page") { offers("새 작업") }
        rule.onNodeWithContentDescription("새 작업").performClick()
        folder("work")
        rule.onNodeWithContentDescription("새 작업").performTextInput("Which files 어디에 있나요?")
        settle()
        rule.onNodeWithContentDescription("시작").performClick()
        until("the answer") { shows("안내는 docs/안내.md에 있습니다.") }
        until("the end of the turn") { app.cores.computers.value.single().sessions.none { it.working } }
        settle()
        picture("files-named")
        rule.onNodeWithText("안내는", substring = true).performFirstLinkClick()
        until("what the Markdown says") { rule.onAllNodesWithText("첫 줄입니다.").fetchSemanticsNodes().isNotEmpty() }
        picture("file-markdown")
        back()
        rule.onNodeWithText("보고서는", substring = true).performFirstLinkClick()
        until("its page") { offers("1페이지 중 1페이지") }
        picture("file-pdf")
        rule.runOnUiThread { app.going.value = Place.Home }
        until("the first page again") { offers("새 작업") }
    }

    private fun isOn(heard: String): Boolean {
        settle()
        return rule.onNodeWithContentDescription(heard, substring = true).fetchSemanticsNode().config[SemanticsProperties.ToggleableState] == ToggleableState.On
    }

    private fun write(words: String) {
        rule.onNode(hasSetTextAction()).performTextInput(words)
        settle()
        rule.onNodeWithContentDescription("보내기").performClick()
    }

    /** While the task waits for its leave, the chat beside it is asked, stopped, asked again and cleared, and its line leads to the request. */
    private fun askBeside() {
        val ref = app.cores.computers.value.single().sessions.single().ref
        val chat = { app.cores.sideChat(ref).value }
        val before = app.cores.conversation(ref).value.rows
        rule.onNodeWithContentDescription("사이드 채팅 열기").performClick()
        until("who answers") { chat().answers != null && shows("작업에 대한 질문") }
        assertTrue("the task waits", shows("승인 대기 중"))
        picture("side-empty")
        write("Side question 하나")
        until("the first answer") { shows("Beside the task.") && !chat().isAnswering }
        write("Side question 둘")
        rule.onNodeWithContentDescription("중지").performClick()
        until("that it is stopped") { shows("중지됨") }
        assertEquals(listOf(SideState.Done, SideState.Stopped), chat().exchanges.map { it.state })
        picture("side-stopped")
        rule.onNodeWithText("다시 시도").performClick()
        until("the third answer") { chat().exchanges.map { it.state } == listOf(SideState.Done, SideState.Stopped, SideState.Done) }
        until("it on the screen") { rule.onAllNodesWithText("Beside the task.").fetchSemanticsNodes().size == 2 && offers("보내기") }
        picture("side-three")
        rule.onNodeWithContentDescription("더 보기").performClick()
        settle()
        rule.onNodeWithText("지우기").performClick()
        settle()
        rule.onAllNodesWithText("지우기").onLast().performClick()
        until("nothing left") { chat().exchanges.isEmpty() && shows("작업에 대한 질문") }
        rule.onNodeWithText("승인 대기 중", substring = true).performClick()
        until("the request itself") { shows("명령어 실행 승인") }
        repeat(2) {
            rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
            settle()
        }
        until("the conversation") { shows("허용") }
        assertEquals("nothing of it is in the conversation", before, app.cores.conversation(ref).value.rows)
    }

    private fun converse() {
        until("the computer") { app.cores.computers.value.single().run { there && known } }
        picture("home")
        rule.onNodeWithContentDescription("새 작업").performTextInput("Build it 만들어 주세요")
        settle()
        rule.onNodeWithContentDescription("시작").performClick()
        until("the request") { shows("허용") }
        until("the steps") { shows("단계 3개 중 0개 완료, 명령 실행하기") }
        picture("asked")
        askBeside()
        ShadowSystemClock.advanceBy(Duration.ofSeconds(1))
        settle()
        rule.onNodeWithText("허용").performTouchInput { click() }
        until("the answer") { shows("조각 59") }
        until("the end of the turn") { app.cores.computers.value.single().sessions.single().run { !working && waitsFor == null } }
        assertEquals("its card is gone", 0, rule.onAllNodesWithText("허용").fetchSemanticsNodes().size)
        // Two are left that nobody is at, and after a while that is said.
        until("the word that they rest") { shows("단계 3개 중 1개 완료, 멈춤, 결과 알리기") }
        picture("answered")
        rule.onNodeWithText("단계 3개 중 1개 완료", substring = true).performClick()
        until("all of them") { shows("정리하기") && shows("완료한 단계 1개") }
        picture("steps")
        // The sheet is a window of its own, and the way back leads out of that first.
        rule.runOnUiThread { (ShadowDialog.getLatestDialog() as ComponentDialog).onBackPressedDispatcher.onBackPressed() }
        until("the conversation again") { !shows("정리하기") }

        rule.onNode(hasSetTextAction()).performTextInput("고맙습니다. 이어서 해 주세요.")
        settle()
        rule.onNodeWithContentDescription("보내기").performClick()
        val ref = app.cores.computers.value.single().sessions.single().ref
        until("the second end") { app.cores.conversation(ref).value.rows.count { it.content is Content.TurnEnd } == 2 }
        until("nothing left to be sent") { app.outbox.all.value.isEmpty() }
        assertEquals("the message is there once", 1, rule.onAllNodesWithText("고맙습니다. 이어서 해 주세요.").fetchSemanticsNodes().size)
        picture("gone-on")
    }

    private companion object {
        /** The hooks that the script has put there, as a screen reader calls their switches. */
        const val OWN_HOOK = "도구 실행 전, echo"
        const val FOLDER_HOOK = "도구 실행 전, true, read"
    }
}
