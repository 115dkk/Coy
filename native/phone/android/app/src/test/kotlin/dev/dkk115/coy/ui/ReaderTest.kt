package dev.dkk115.coy.ui

import android.content.ClipboardManager
import android.graphics.Bitmap
import android.os.Looper
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.doubleClick
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performFirstLinkClick
import androidx.compose.ui.test.performScrollToIndex
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeLeft
import androidx.compose.ui.unit.dp
import androidx.core.graphics.createBitmap
import androidx.test.core.app.ApplicationProvider
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.add
import dev.dkk115.coy.core.FakeCore.Companion.end
import dev.dkk115.coy.core.FakeCore.Companion.reply
import dev.dkk115.coy.core.FakeCore.Companion.rowsAt
import dev.dkk115.coy.core.FakeCore.Companion.seen
import dev.dkk115.coy.core.FakeCore.Companion.session
import dev.dkk115.coy.core.SeenFailure
import dev.dkk115.coy.core.SeenKind
import dev.dkk115.coy.core.SeenPage
import dev.dkk115.coy.core.SeenPicture
import dev.dkk115.coy.core.SeenText
import dev.dkk115.coy.model.SessionRef
import kotlinx.coroutines.CompletableDeferred
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.io.ByteArrayOutputStream

/** From the name of a file in an answer to what is in it, and back, over a core that a test plays. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h800dp-xhdpi")
class ReaderTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private val core = FakeCore()
    private val app get() = ApplicationProvider.getApplicationContext<CoyApp>()

    @Before
    fun connect() {
        rule.runOnUiThread { app.cores.add("pc", "Office", way = core.way) }
        rule.waitForIdle()
        core.online()
        core.sessions(add(0, session("a", "Release", folder = "/w/app")))
        settle()
        rule.onNodeWithText("Release", substring = true).performClick()
        settle()
    }

    private fun settle() = repeat(4) {
        shadowOf(Looper.getMainLooper()).idle()
        rule.waitForIdle()
        rule.mainClock.advanceTimeBy(300)
    }

    private fun shows(text: String) = rule.onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty()

    private fun says(text: String) = rule.onAllNodesWithContentDescription(text, substring = true).fetchSemanticsNodes().isNotEmpty()

    private fun until(what: String, there: () -> Boolean) = rule.waitUntil(what, 5_000) {
        shadowOf(Looper.getMainLooper()).idle()
        there()
    }

    /** The agent names a file, and the person presses on it. */
    private fun press(path: String) {
        core.rows("a", rowsAt(0, 0, reply("r", "I wrote `$path`.", linked = "I wrote [`$path`](<$path>)."), end("e")))
        until("the answer") { shows("I wrote") }
        settle()
        follow("I wrote")
    }

    private fun follow(text: String) {
        rule.onNodeWithText(text, substring = true).performFirstLinkClick()
        settle()
    }

    private fun back() {
        rule.onNodeWithContentDescription("Back").performClick()
        settle()
    }

    private fun asked(begins: String) = core.asked.filter { it.startsWith(begins) }

    private fun lines(numbers: IntRange) = numbers.joinToString("") { "line $it\n" }

    private fun png(width: Int, height: Int, color: Int = android.graphics.Color.WHITE): ByteArray = ByteArrayOutputStream()
        .also { out ->
            createBitmap(width, height).apply { eraseColor(color) }.compress(Bitmap.CompressFormat.PNG, 100, out)
        }.toByteArray()

    private fun page(number: Int, width: Int, count: Int = 12, revision: String = "1") =
        SeenPage(count.toUInt(), width.toUInt(), (width * 1.4f).toUInt(), png(width, (width * 1.4f).toInt()), revision).also { check(number < count) }

    @Test
    fun `a name in an answer opens the file at its line, and back leads to the conversation`() {
        core.onFile = { seen("src/main.rs") }
        core.onText = { _, _ -> SeenText(lines(1..400), null, false) }
        press("src/main.rs:120")
        until("the line") { shows("line 120") }
        assertEquals(listOf("find a src/main.rs"), asked("find"))
        assertTrue("the bar says which file and where", shows("main.rs") && shows("/w/app/src"))
        val top = rule.onNodeWithText("line 120").getUnclippedBoundsInRoot().top
        assertTrue("in the upper part of the screen, with what is before it: $top", top > 220.dp && top < 360.dp)
        assertFalse("a screen reader does not hear the numbers", shows("120") && rule.onAllNodesWithText("120").fetchSemanticsNodes().isNotEmpty())
        back()
        assertTrue(shows("I wrote"))
        rule.onNodeWithContentDescription("Copy response").performClick()
        settle()
        val copied = app.getSystemService(ClipboardManager::class.java).primaryClip?.getItemAt(0)?.text
        assertEquals("what is copied has no links", "I wrote `src/main.rs`.".replace("main.rs", "main.rs:120"), copied.toString())
    }

    @Test
    fun `what is selected stays so while the person scrolls away from it and back`() {
        core.onFile = { seen("src/main.rs") }
        core.onText = { _, _ -> SeenText(lines(1..400), null, false) }
        press("src/main.rs:120")
        until("the line") { shows("line 120") }
        rule.onNodeWithText("line 120").performTouchInput { longClick(centerLeft) }
        settle()
        for (place in listOf(380, 0, 110)) {
            rule.onNode(hasScrollToIndexAction()).performScrollToIndex(place)
            settle()
        }
        rule.onNodeWithText("line 121").performTouchInput { longClick(centerLeft) }
        settle()
        assertTrue(shows("line 120"))
    }

    @Test
    fun `a line far down is read up to, the rest while the person scrolls, and all of it can be copied`() {
        core.onFile = { seen("log.txt", size = 30_000) }
        core.onText = { _, from ->
            when (from) {
                0 -> SeenText(lines(1..1_000) + "line 10", 7_000u, false)
                7_000 -> SeenText("01 is whole\n" + lines(1_002..2_000), 14_000u, false)
                else -> SeenText(lines(2_001..2_500), null, false)
            }
        }
        press("log.txt:1001")
        until("the line that came in two parts") { shows("line 1001 is whole") }
        assertEquals(listOf("text log.txt 0", "text log.txt 7000"), asked("text"))
        rule.onNode(hasScrollToIndexAction()).performScrollToIndex(1_950)
        until("the last part") { asked("text").size == 3 }
        rule.onNode(hasScrollToIndexAction()).performScrollToIndex(2_499)
        until("the end") { shows("line 2500") }
        rule.onNodeWithContentDescription("Copy all").performClick()
        settle()
        val copied = app.getSystemService(ClipboardManager::class.java).primaryClip?.getItemAt(0)?.text.toString()
        assertEquals(2_500, copied.trimEnd().lines().size)
    }

    @Test
    fun `when the computer has let go of the rest, the file is read from its beginning`() {
        var isLost = true
        core.onFile = { seen("log.txt", size = 30_000) }
        core.onText = { _, from ->
            if (from > 0 && isLost) throw SeenFailure.Failed()
            if (from == 0) SeenText(lines(1..300), 2_000u, false) else SeenText(lines(301..600), null, false)
        }
        press("log.txt")
        until("the failure") { asked("text log.txt 2000").isNotEmpty() }
        settle()
        rule.onNode(hasScrollToIndexAction()).performScrollToIndex(300)
        until("what has become of the rest") { shows("The rest could not be loaded") }
        rule.onNodeWithText("Try again").performClick()
        until("another try") { asked("text log.txt 0").size == 2 }
        isLost = false
        settle()
        rule.onNode(hasScrollToIndexAction()).performScrollToIndex(300)
        settle()
        if (shows("Try again")) rule.onNodeWithText("Try again").performClick()
        settle()
        rule.onNode(hasScrollToIndexAction()).performScrollToIndex(599)
        until("the end") { shows("line 600") }
    }

    @Test
    fun `Markdown is read, its links lead on from its folder, and the way back has what was read`() {
        val guide = "# Guide\n\nSee [the source](../src/a.rs:2).\n\n- one\n"
        core.onFile = { if (it.endsWith("guide.md")) seen("docs/guide.md", SeenKind.MARKDOWN) else seen("src/a.rs") }
        core.onText = { file, _ -> SeenText(if (file.kind == SeenKind.MARKDOWN) guide else "one\ntwo\n", null, false) }
        press("docs/guide.md")
        until("what it says") { shows("See the source") && !shows("# Guide") }
        rule.onNodeWithText("Source").performClick()
        settle()
        assertTrue(shows("# Guide"))
        rule.onNodeWithText("Read").performClick()
        settle()
        follow("See the source")
        until("the other file") { shows("two") }
        assertEquals("find a /w/app/docs/../src/a.rs", asked("find").last())
        back()
        assertTrue(shows("See the source"))
        assertEquals("nothing was asked for again", 1, asked("text docs/guide.md").size)
    }

    @Test
    fun `a named line of Markdown is shown in its source`() {
        core.onFile = { seen("docs/guide.md", SeenKind.MARKDOWN) }
        core.onText = { _, _ -> SeenText("# Guide\n\nText.\n", null, false) }
        press("docs/guide.md:3")
        until("the source") { shows("# Guide") }
    }

    @Test
    fun `a picture is asked for once more when it is enlarged, and not again`() {
        core.onFile = { seen("art/logo.png", SeenKind.PICTURE) }
        core.onPicture = { _, width, _ -> SeenPicture(png(if (width > 1_000) 1_500 else 600, if (width > 1_000) 1_000 else 400), 3_000u, 2_000u) }
        press("art/logo.png")
        until("the picture by its name") { says("logo.png") }
        assertEquals(1, asked("picture").size)
        rule.onNodeWithContentDescription("logo.png").performTouchInput { doubleClick() }
        until("more points") { asked("picture").size == 2 }
        assertEquals("picture art/logo.png 4096x4096", asked("picture").last())
        settle()
        repeat(2) {
            rule.onNodeWithContentDescription("logo.png").performTouchInput { doubleClick() }
            settle()
        }
        assertEquals("once is enough", 2, asked("picture").size)
    }

    @Test
    fun `of a document the pages near the one in sight are asked for, as wide as they are seen`() {
        core.onFile = { seen("report.docx", SeenKind.DOCUMENT) }
        core.onDocument = { number, width, _ -> page(number, width) }
        press("report.docx")
        // 360 dp at two points each, less the edges.
        until("the pages in sight and the next one") { asked("page").size >= 3 }
        settle()
        assertEquals(listOf(0, 1, 2).map { "page $it of report.docx 688" }, asked("page"))
        assertTrue(says("Page 1 of 12") && says("Page 2 of 12"))
        rule.onNode(hasScrollToIndexAction()).performScrollToIndex(8)
        until("those down there") { asked("page 9").isNotEmpty() && asked("page 7").isNotEmpty() }
        assertTrue("none between", asked("page 4").isEmpty())
        rule.onNodeWithContentDescription("Page 9 of 12").performClick()
        until("the page by itself, with more points") { "page 8 of report.docx 2400" in core.asked }
        settle()
        assertEquals("the page alone", 1, rule.onAllNodesWithContentDescription("of 12", substring = true).fetchSemanticsNodes().size)
        // Fitted again, a finger leads to the next one.
        rule.onNodeWithContentDescription("Page 9 of 12").performTouchInput { doubleClick() }
        settle()
        rule.onNodeWithContentDescription("Page 9 of 12").performTouchInput { swipeLeft() }
        until("the next one") { says("Page 10 of 12") && "page 9 of report.docx 2400" in core.asked }
        back()
        assertTrue("all of them again, where the person was last", says("Page 10 of 12") && says("Page 9 of 12"))
        back()
        assertTrue(shows("I wrote"))
    }

    @Test
    fun `a page that cannot be made leaves the others, and can be tried again`() {
        var isBroken = true
        core.onFile = { seen("deck.pptx", SeenKind.DOCUMENT) }
        core.onDocument = { number, width, _ -> if (number == 1 && isBroken) throw SeenFailure.Failed() else page(number, width, count = 2) }
        press("deck.pptx")
        until("what has become of it") { shows("This page cannot be shown") }
        isBroken = false
        rule.onNodeWithText("Try again").performClick()
        until("the page") { !shows("This page cannot be shown") }
    }

    @Test
    fun `a document opens with its password, which is kept nowhere but here`() {
        val typed = ArrayList<String?>()
        core.onFile = { seen("pay.pdf", SeenKind.DOCUMENT) }
        core.onDocument = { number, width, password ->
            typed += password
            if (password != "secret7") throw SeenFailure.Password(password != null)
            page(number, width, count = 1)
        }
        press("pay.pdf")
        until("the question") { shows("This document is protected with a password.") }
        rule.onNodeWithText("Open file").assertIsNotEnabled()
        assertFalse(shows("The password is not correct."))
        rule.onNode(hasSetTextAction()).performTextInput("wrong")
        rule.onNodeWithText("Open file").performClick()
        until("that it is wrong") { shows("The password is not correct.") }
        rule.onNode(hasSetTextAction()).performTextReplacement("secret7")
        rule.onNodeWithText("Open file").performClick()
        until("the page") { says("Page 1 of 1") }
        assertEquals(listOf(null, "wrong", "secret7"), typed)
        assertFalse("not in what is kept of the way", "secret7" in Place.File(SessionRef("pc", "a"), "pay.pdf").words().toString())
        back()
        follow("I wrote")
        until("the question once more") { shows("This document is protected with a password.") }
    }

    @Test
    fun `every trouble has its words, and a second try only where that can help`() {
        var why: () -> SeenFailure = { SeenFailure.Gone() }
        core.onFile = { throw why() }
        press("report.docx")
        val words =
            listOf(
                Triple({ SeenFailure.Gone() }, "The file isn’t there any more", false),
                Triple({ SeenFailure.OldComputer() }, "Update Coy on Office", false),
                Triple({ SeenFailure.NotAFile() }, "This is not a file.", false),
                Triple({ SeenFailure.Outside() }, "The file is outside the projects of this computer", false),
                Triple({ SeenFailure.Denied() }, "The system does not allow it.", false),
                Triple({ SeenFailure.TooLarge() }, "This file is too large to display here.", false),
                Triple({ SeenFailure.NoOffice() }, "Microsoft Office or LibreOffice is needed", true),
                Triple({ SeenFailure.Locked() }, "This file is password-protected and can't be previewed.", false),
                Triple({ SeenFailure.Damaged("exit status 77") }, "exit status 77", false),
                Triple({ SeenFailure.Failed() }, "The file could not be opened", true),
            )
        for ((failure, said, canHelp) in words) {
            why = failure
            back()
            follow("I wrote")
            until(said) { shows(said) }
            assertEquals(said, canHelp, shows("Try again"))
        }
        core.onFile = { seen("report.txt") }
        core.onText = { _, _ -> SeenText("all is well\n", null, false) }
        rule.onNodeWithText("Try again").performClick()
        until("the file") { shows("all is well") }
    }

    @Test
    fun `a file opens by itself once the computer is there again`() {
        core.onFile = { throw SeenFailure.Away() }
        press("notes.txt")
        until("why there is nothing") { shows("Not connected") }
        core.away()
        settle()
        core.onFile = { seen("notes.txt") }
        core.onText = { _, _ -> SeenText("all is well\n", null, false) }
        core.online()
        until("the file") { shows("all is well") }
    }

    @Test
    fun `what is read anew keeps its place, and what is no text says so`() {
        core.onFile = { seen("log.txt") }
        core.onText = { _, _ -> SeenText(lines(1..300), null, false) }
        press("log.txt:200")
        until("the line") { shows("line 200") }
        core.onText = { _, _ -> SeenText(lines(1..199) + "another\n" + lines(201..300), null, false) }
        rule.onNodeWithContentDescription("Reload").performClick()
        until("what is new") { shows("another") }
        assertTrue(shows("line 201"))
        core.onText = { _, _ -> SeenText("", null, true) }
        rule.onNodeWithContentDescription("Reload").performClick()
        until("that it cannot be shown") { shows("This file cannot be shown on the phone") }
        assertTrue("with its size", shows("1\u00a0KB"))
    }

    @Test
    fun `nothing is said for a moment, and then that it goes on`() {
        val slow = CompletableDeferred<SeenPage>()
        core.onFile = { seen("report.docx", SeenKind.DOCUMENT) }
        core.onDocument = { _, _, _ -> slow.await() }
        press("report.docx")
        until("what is under way") { shows("Preparing the pages") }
        slow.complete(page(0, 688, count = 1))
        until("the page") { says("Page 1 of 1") }
        assertFalse(shows("Preparing the pages"))
    }

    @Test
    fun `an app that was ended in a file opens it again`() {
        val ref = SessionRef("pc", "a")
        for (place in listOf(Place.File(ref, "src/a b.rs", 12), Place.File(ref, "C:\\w\\보고서.docx"))) assertEquals(place, Places.place(place.words()))
    }

    @Test
    fun `a file leads to another and back to itself`() {
        core.onFile = { path -> seen(path.substringAfterLast('/'), SeenKind.MARKDOWN) }
        core.onText = { file, _ -> SeenText(if (file.name == "a.md") "to [b](b.md)" else "on [a](a.md)", null, false) }
        press("a.md")
        until("the first") { shows("to b") }
        follow("to b")
        until("the second") { shows("on a") }
        follow("on a")
        until("the first again") { shows("to b") }
        repeat(2) { back() }
        assertTrue("the way goes back as it came", shows("to b"))
        back()
        assertTrue(rule.onAllNodesWithText("I wrote", substring = true).onFirst().fetchSemanticsNode().config.toString().isNotEmpty())
    }
}
