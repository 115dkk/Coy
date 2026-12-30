package dev.dkk115.coy.ui

import android.net.Uri
import android.os.Looper
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.test.core.app.ApplicationProvider
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.core.Attachment
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.add
import dev.dkk115.coy.core.FakeCore.Companion.reply
import dev.dkk115.coy.core.FakeCore.Companion.rowsAt
import dev.dkk115.coy.core.FakeCore.Companion.session
import dev.dkk115.coy.core.FakeCore.Companion.state
import dev.dkk115.coy.core.FileRefusal
import dev.dkk115.coy.core.PhoneFailure
import dev.dkk115.coy.core.RowContent
import dev.dkk115.coy.core.RowItem
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** A picture on its whole way, from the field to its place in the conversation, over the store as it is. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h640dp-xhdpi")
class PictureWayTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private val core = FakeCore()
    private val app get() = ApplicationProvider.getApplicationContext<CoyApp>()

    private fun until(what: String, there: () -> Boolean) = rule.waitUntil(what, 10_000) {
        shadowOf(Looper.getMainLooper()).idle()
        there()
    }

    private fun shows(text: String) = rule.onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty()

    private fun offers(says: String) = rule.onAllNodesWithContentDescription(says, substring = true).fetchSemanticsNodes().isNotEmpty()

    @Test
    fun `a picture that was refused is named, sent once more, and drawn where it has arrived`() {
        rule.runOnUiThread { app.cores.add("pc", "Office", way = core.way) }
        rule.waitForIdle()
        core.online()
        core.sessions(add(0, session("a", "Release")))
        until("the list") { shows("Release") }
        rule.onNodeWithText("Release").performClick()
        until("the conversation") { offers("Message") }
        core.rows("a", rowsAt(0, 0, reply("1", "Hello there")), state = state())
        until("the answer") { shows("Hello there") }

        val at = Uri.parse("content://keyboard/shot.png")
        val bytes = photo(1).readBytes()
        shadowOf(app.contentResolver).registerInputStreamSupplier(at) { bytes.inputStream() }
        rule.onNode(hasSetTextAction()).performTextInput("Look")
        rule.runOnUiThread { rule.activity.input().commit(at) }
        until("the picture at the field") { offers("Photo 1") }

        core.onSend = { _, _ -> throw PhoneFailure.File("shot.png", FileRefusal.UNREADABLE) }
        rule.onNodeWithContentDescription("Send").performClick()
        until("why it did not go") { shows("Not sent because of “shot.png”") }
        assertTrue("it is still seen there", offers("Photo 1"))
        core.onSend = { _, _ -> FakeCore.forever() }
        rule.onNodeWithText("Send again").performClick()
        until("it is on its way") { shows("Sending") }

        val asked = ArrayList<String>()
        core.onThumbnail = { asked.add(it).let { _ -> bytes } }
        val sent =
            RowContent.Person(
                "Look",
                listOf(core.names.last()),
                listOf(Attachment("shot.png", "image/png", "ref"), Attachment("a.csv", "text/csv", null)),
                false,
                emptyList(),
                null,
            )
        core.rows("a", rowsAt(1, 0, RowItem("2", 1, sent)))
        until("its own row") { !shows("Sending") && shows("a.csv") }
        until("the small picture of the computer") { asked.isNotEmpty() }
        assertEquals(listOf("ref"), asked)
        assertTrue("it is drawn and not named", offers("Photo 1") && !shows("shot.png"))
        assertEquals("once", 1, rule.onAllNodesWithText("Look").fetchSemanticsNodes().size)
    }
}
