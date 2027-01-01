package dev.dkk115.coy.ui

import android.os.Looper
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.test.core.app.ApplicationProvider
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.add
import dev.dkk115.coy.core.FakeCore.Companion.session
import dev.dkk115.coy.core.FolderFailure
import dev.dkk115.coy.core.FolderInside
import dev.dkk115.coy.core.FolderPlace
import dev.dkk115.coy.core.FolderPlaceKind
import dev.dkk115.coy.core.FolderShown
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** From the field for a new task to a folder of the computer and back, over the app as it is. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h800dp-xhdpi")
class FoldersTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private val core = FakeCore()
    private val app get() = ApplicationProvider.getApplicationContext<CoyApp>()

    /** D:\ with work in it, work with coy and win in it; and the person's own folder. */
    private fun folder(path: String?): FolderShown = when (path) {
        null, HOME -> shown(HOME, "mina", "C:\\Users", "Documents")
        "C:\\Users" -> shown("C:\\Users", "Users", "C:\\", "mina")
        "C:\\" -> shown("C:\\", "C:\\", null, "Users")
        "D:\\" -> shown("D:\\", "D:\\", null, "work")
        "D:\\work" -> shown("D:\\work", "work", "D:\\", "coy", "win")
        "D:\\work\\coy" -> shown("D:\\work\\coy", "coy", "D:\\work")
        "D:\\work\\notes" -> shown("D:\\work\\notes", "notes", "D:\\work")
        else -> throw FolderFailure.Denied()
    }

    private val drives =
        listOf(
            FolderPlace(FolderPlaceKind.HOME, HOME, "mina"),
            FolderPlace(FolderPlaceKind.DRIVE, "C:\\", ""),
            FolderPlace(FolderPlaceKind.DRIVE, "D:\\", "Data"),
        )

    private fun shown(path: String, name: String, parent: String?, vararg inside: String) =
        FolderShown(path, name, parent, inside.map { FolderInside(it, path.trimEnd('\\') + "\\" + it, it == "coy") }, false)

    @Before
    fun connect() {
        core.onLook = ::folder
        core.onPlaces = { drives }
        rule.runOnUiThread { app.cores.add("pc", "Office", way = core.way) }
        rule.waitForIdle()
        core.online()
        core.sessions(add(0, session("a", "Release")))
        settle()
        rule.onNodeWithContentDescription("New task").performClick()
        rule.runOnUiThread { rule.activity.keyboard(520) }
        settle()
        says("Folder to work in, No project")
        text("Choose another folder")
        until("the first folder") { there("mina") }
    }

    private fun settle() = repeat(4) {
        shadowOf(Looper.getMainLooper()).idle()
        rule.waitForIdle()
        rule.mainClock.advanceTimeBy(400)
    }

    private fun until(what: String, there: () -> Boolean) = rule.waitUntil(what, 5_000) {
        shadowOf(Looper.getMainLooper()).idle()
        there()
    }

    private fun there(text: String) = rule.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty()

    /** Which of the nodes with this text can be seen: the pane with the places is there as well while it is closed, beside the screen. */
    private fun seen(text: String): Int {
        val nodes = rule.onAllNodesWithText(text).fetchSemanticsNodes()
        return nodes.indexOfFirst { it.boundsInRoot.width > 0 && it.boundsInRoot.left >= 0 }
    }

    private fun press(text: String) {
        assertTrue("$text can be seen", seen(text) >= 0)
        rule.onAllNodesWithText(text)[seen(text)].performClick()
        settle()
    }

    private fun offers(says: String) = rule.onAllNodesWithContentDescription(says, substring = true).fetchSemanticsNodes().isNotEmpty()

    private fun text(text: String) {
        rule.onNodeWithText(text).performClick()
        settle()
    }

    private fun says(says: String) {
        rule.onNodeWithContentDescription(says).performClick()
        settle()
    }

    private fun back() {
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        settle()
    }

    private fun toWork() {
        says("Drives and folders")
        text("Data (D:)")
        text("work")
    }

    @Test
    fun `a folder is found from the drives, and the next task works in it`() {
        toWork()
        assertTrue("its path stands under its name", there("D:\\work") && there("coy"))
        text("coy")
        assertTrue(there("No folders inside"))
        text("Choose this folder")
        assertEquals("choose D:\\work\\coy", core.asked.last { it.startsWith("choose") })
        assertTrue("back at the field, with the folder", offers("Folder to work in, coy"))
    }

    @Test
    fun `back goes the way that the person came, and leaves without a choice at its beginning`() {
        toWork()
        text("Parent folder")
        assertTrue("up is a step of the way too", there("D:\\") && there("work"))
        back()
        assertTrue(there("coy") && there("win"))
        back()
        assertTrue(there("work") && !there("coy"))
        back()
        assertTrue("where it began", there("mina"))
        back()
        assertTrue("nothing was chosen", offers("Folder to work in, No project"))
        assertTrue(core.asked.none { it.startsWith("choose") })
    }

    @Test
    fun `back closes the drives first`() {
        says("Drives and folders")
        assertTrue(there("Data (D:)"))
        back()
        assertTrue("still in the folder", there("mina") && offers("Drives and folders"))
        rule.onNodeWithText("Choose this folder").assertIsEnabled()
    }

    @Test
    fun `the computer lies above its drives, and leads from one to another`() {
        text("Parent folder")
        text("Parent folder")
        assertTrue("the root of the first drive", there("C:\\") && there("Users"))
        text("Parent folder")
        assertTrue("all drives, under the computer's own name", seen("This PC") >= 0 && seen("Office") >= 0 && seen("C:") >= 0 && seen("Data (D:)") >= 0)
        assertTrue("the person's folders are none of them", seen("Home folder") < 0)
        rule.onNodeWithText("Parent folder").assertIsNotEnabled()
        rule.onNodeWithText("Choose this folder").assertIsNotEnabled()
        assertTrue("nothing can be made there", seen("New folder") < 0)
        press("Data (D:)")
        assertTrue(there("D:\\") && there("work"))
        text("Choose this folder")
        assertEquals("choose D:\\", core.asked.last { it.startsWith("choose") })
        assertTrue("no path of the computer itself was asked for", core.asked.none { it.contains(" :") })
    }

    @Test
    fun `back leads through the computer, and a list of drives that does not come can be asked for again`() {
        core.onPlaces = { throw FolderFailure.Away() }
        rule.runOnUiThread { rule.activity.recreate() }
        settle()
        repeat(3) { text("Parent folder") }
        assertTrue("it says why", seen("This PC") >= 0 && seen("Not connected") >= 0)
        core.onPlaces = { drives }
        press("Try again")
        assertTrue(seen("Data (D:)") >= 0)
        back()
        assertTrue("where the person came from", there("C:\\") && there("Users"))
    }

    @Test
    fun `a folder that is closed says so`() {
        says("Drives and folders")
        text("Data (D:)")
        text("work")
        text("win")
        assertTrue(there("Coy is not allowed to open this folder"))
        rule.onNodeWithText("Choose this folder").assertIsNotEnabled()
        back()
        assertTrue("the way back stays", there("coy"))
    }

    @Test
    fun `a new folder is made in the one that is open, and is gone into`() {
        toWork()
        core.onMake = { parent, name -> if (name == "coy") throw FolderFailure.Taken() else folder("$parent\\$name") }
        text("New folder")
        rule.onNodeWithText("Create").assertIsNotEnabled()
        rule.onNode(hasSetTextAction()).performTextInput("coy")
        text("Create")
        assertTrue("the question stays, and says why", there("A folder or file with this name is already there"))
        rule.onNode(hasSetTextAction()).performTextReplacement(" notes ")
        text("Create")
        assertEquals("make notes in D:\\work", core.asked.last { it.startsWith("make") })
        assertTrue("in the new folder", there("D:\\work\\notes") && there("No folders inside"))
        assertTrue("nothing is asked any more", !there("Create"))
        back()
        assertTrue("the way back stays", there("coy") && there("win"))
    }

    @Test
    fun `an older computer and a folder that cannot be chosen are told`() {
        core.onChoose = { throw FolderFailure.Away() }
        text("Choose this folder")
        assertTrue(there("Not connected") && there("mina"))
        core.onLook = { throw FolderFailure.OldComputer() }
        text("Documents")
        assertTrue(there("The version installed there cannot show its folders on the phone."))
    }

    private companion object {
        const val HOME = "C:\\Users\\mina"
    }
}
