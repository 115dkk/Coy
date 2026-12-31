package dev.dkk115.coy.ui

import android.Manifest
import android.app.Activity
import android.app.Application
import android.content.ComponentName
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Looper
import android.provider.MediaStore
import android.provider.Settings
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsNotFocused
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeUp
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ApplicationProvider
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.add
import dev.dkk115.coy.core.FakeCore.Companion.session
import dev.dkk115.coy.core.PhoneFailure
import dev.dkk115.coy.core.StartContext
import dev.dkk115.coy.core.StartItem
import dev.dkk115.coy.core.StartKind
import dev.dkk115.coy.core.StartPart
import dev.dkk115.coy.store.Outgoing
import dev.dkk115.coy.store.Slot
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** The field for a new task on the first page of the app as it is, over a core that a test plays. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h640dp-xhdpi")
class TaskFieldTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private val core = FakeCore()
    private val app get() = ApplicationProvider.getApplicationContext<CoyApp>()

    @Before
    fun connect() {
        rule.runOnUiThread { app.cores.add("pc", "Office", way = core.way) }
        rule.waitForIdle()
        core.online()
        core.sessions(add(0, *Array(12) { session("s$it", "Session $it") }))
        settle()
    }

    private fun settle() = repeat(3) {
        shadowOf(Looper.getMainLooper()).idle()
        rule.waitForIdle()
        rule.mainClock.advanceTimeBy(300)
    }

    private fun until(what: String, there: () -> Boolean) = rule.waitUntil(what, 5_000) {
        shadowOf(Looper.getMainLooper()).idle()
        there()
    }

    private fun press(says: String) {
        rule.onNodeWithContentDescription(says).performClick()
        settle()
    }

    private fun keyboard(high: Int) {
        rule.runOnUiThread { rule.activity.keyboard(high) }
        settle()
    }

    private fun shows(text: String) = rule.onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty()

    private fun offers(says: String) = rule.onAllNodesWithContentDescription(says, substring = true).fetchSemanticsNodes().isNotEmpty()

    private val field get() = rule.onNodeWithContentDescription("New task")
    private val pieces get() = app.attaching.all.value[Slot.Task].orEmpty()

    private fun write(text: String = "") {
        field.performClick()
        keyboard(520)
        if (text.isNotEmpty()) field.performTextInput(text)
        settle()
    }

    @Test
    fun `the field stays where it is, and what is chosen for a task comes with the keyboard`() {
        assertTrue("nothing before", !offers("Folder to work in"))
        write()
        assertTrue(offers("Folder to work in, No project"))
        assertTrue("there is one computer", !offers("Computer to work on"))
        rule.onNodeWithText("Session 0").assertIsDisplayed()
        keyboard(0)
        field.assertIsNotFocused()
        assertTrue("it goes with it", !offers("Folder to work in"))
        write("Build it")
        keyboard(0)
        field.assertIsNotFocused()
        assertTrue("and stays with a text", offers("Folder to work in") && shows("Build it"))
        rule.onNodeWithContentDescription("Start").assertIsEnabled()
    }

    @Test
    fun `whoever turns to the list leaves the field, and what is touched there does what it does`() {
        write("Build it")
        rule.onNodeWithText("Session 1").performTouchInput { swipeUp() }
        settle()
        field.assertIsNotFocused()
        write()
        field.assertIsFocused()
        rule.onNodeWithText("Session 2").performTouchInput { click() }
        until("the conversation") { offers("Message") }
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        until("the list") { shows("Session 2") && offers("New task") }
        field.assertIsNotFocused()
        assertTrue("nothing is lost", shows("Build it"))
    }

    @Test
    fun `whoever comes back and types at once has what is chosen for a task`() {
        for (wait in listOf(0L, 50L, 150L, 250L, 400L)) {
            rule.onNodeWithText("Session 2").performTouchInput { click() }
            until("the conversation") { offers("Message") }
            settle()
            rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
            rule.mainClock.advanceTimeBy(wait)
            until("the field") { offers("New task") }
            write()
            assertTrue("after $wait ms", offers("Folder to work in"))
            keyboard(0)
        }
    }

    @Test
    fun `a folder is chosen from a list, for which the keyboard goes and comes back`() {
        write("Build it")
        press("Folder to work in, No project")
        until("the folders") { shows("/w/app") }
        field.assertIsNotFocused()
        rule.onNodeWithText("/w/app").performClick()
        until("the choice") { offers("Folder to work in, app") }
        until("the end of the sheet") { !shows("/w/app") }
        settle()
        field.assertIsFocused()
        core.onStart = { _, _ -> FakeCore.forever() }
        press("Start")
        until("the task") { core.asked.contains("start /w/app Build it") }
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        until("the list") { offers("New task") }
        field.assertIsNotFocused()
        rule.onNodeWithContentDescription("Start").assertIsNotEnabled()
        write()
        assertTrue("the next one begins anew", offers("Folder to work in, No project"))
    }

    @Test
    fun `a refused task comes back into the field with its folder, and the keyboard with it`() {
        core.onStart = { _, _ -> throw PhoneFailure.Refused(null, "no") }
        write("Build it")
        press("Folder to work in, No project")
        until("the folders") { shows("/w/app") }
        rule.onNodeWithText("/w/app").performClick()
        until("the choice") { offers("Folder to work in, app") }
        press("Start")
        until("the refusal") { shows("The task did not start") }
        keyboard(0)
        rule.onNodeWithText("Edit").performClick()
        until("the field") { offers("New task") }
        settle()
        field.assertIsFocused()
        assertEquals("Build it", app.drafts.task().text.toString())
        assertTrue(offers("Folder to work in, app"))
        assertTrue("nothing is left of it", app.outbox.all.value.isEmpty() && !shows("The task did not start"))
    }

    @Test
    fun `what a task would begin with stands beside its folder, and leads to the settings`() {
        val parts =
            listOf(
                StartPart(StartKind.BASE, "4.9k", emptyList(), "instructions"),
                StartPart(StartKind.FILES, "2.1k", listOf(StartItem("/w/app/AGENTS.md", "2.1k")), null),
            )
        core.onStarting = { folder, _, _ -> if (folder == null) null else StartContext("7k", "200k", 4u, false, parts, listOf("linear")) }
        write("Build it")
        assertTrue("a computer that does not say", !offers("Expected starting context"))
        press("Folder to work in, No project")
        until("the folders") { shows("/w/app") }
        rule.onNodeWithText("/w/app").performClick()
        until("its size") { offers("Expected starting context, 7k") }
        press("Expected starting context, 7k")
        until("the parts") { shows("7k / 200k") && shows("AGENTS.md") }
        assertTrue(shows("Still connecting, not counted yet: linear"))
        rule.onNodeWithText("Global instructions").performClick()
        until("the page") { core.asked.contains("settings instructions") }
    }

    private fun picture(name: String): Uri = Uri.parse("content://keyboard/$name").also { at ->
        val bytes = photo(1).readBytes()
        shadowOf(app.contentResolver).registerInputStreamSupplier(at) { bytes.inputStream() }
    }

    @Test
    fun `a picture that the keyboard hands over goes with the task, and one that is taken out does not`() {
        write()
        rule.runOnUiThread { rule.activity.input().run { listOf("1.png", "2.png").forEach { commit(picture(it)) } } }
        until("the pictures") { offers("Photo 1") && offers("Photo 2") }
        press("Take out of the message, Photo 1")
        assertEquals(1, pieces.size)
        val left = pieces.single().id
        core.onStart = { _, _ -> FakeCore.forever() }
        press("Start")
        val task =
            app.outbox.all.value
                .single()
        assertEquals("without a word", "", task.text)
        assertEquals(listOf(left), task.files.map { it.id })
        assertTrue("the field has nothing any more", pieces.isEmpty())
        assertTrue("its screen shows it", offers("Photo 1") && shows("New task"))
        assertEquals(true, task.task && task.state != Outgoing.State.Refused)
    }

    /** The phone's answer to the last question for a right. */
    @Suppress("DEPRECATION")
    private fun answer(result: Int) {
        val asked = shadowOf(rule.activity).lastRequestedPermission
        assertEquals(listOf(Manifest.permission.CAMERA), asked.requestedPermissions.toList())
        rule.runOnUiThread { rule.activity.onRequestPermissionsResult(asked.requestCode, asked.requestedPermissions, intArrayOf(result)) }
        settle()
    }

    @Test
    fun `the camera is asked for where it is needed, and the way to the settings stands there once it is refused for good`() {
        val phone = shadowOf(app as Application)
        shadowOf(app.packageManager).run {
            val camera = ComponentName("camera", "camera.Take")
            addActivityIfNotPresent(camera)
            addIntentFilterForActivity(camera, IntentFilter(MediaStore.ACTION_IMAGE_CAPTURE).apply { addCategory(Intent.CATEGORY_DEFAULT) })
        }
        // The app looks for a camera when its page opens.
        rule.runOnUiThread { app.going.value = Place.Settings }
        until("another page") { !offers("New task") }
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        until("the first page") { offers("New task") }
        settle()
        press("Add to the message")
        for (words in listOf("Photos", "Camera", "File")) rule.onNodeWithText(words).assertIsDisplayed()
        assertTrue(shows("Goes into the folder of the new task"))
        phone.denyPermissions(Manifest.permission.CAMERA)
        rule.onNodeWithText("Camera").performClick()
        settle()
        answer(PackageManager.PERMISSION_DENIED)
        rule.onNodeWithText("Allow the camera for Coy in your phone’s settings").performClick()
        settle()
        assertEquals(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, shadowOf(rule.activity).nextStartedActivity.action)
        // They allow it there and come back.
        phone.grantPermissions(Manifest.permission.CAMERA)
        rule.activityRule.scenario.moveToState(Lifecycle.State.STARTED)
        rule.activityRule.scenario.moveToState(Lifecycle.State.RESUMED)
        settle()
        val went = generateSequence { shadowOf(rule.activity).nextStartedActivityForResult }.first { it.intent.action == MediaStore.ACTION_IMAGE_CAPTURE }

        @Suppress("DEPRECATION")
        val at = went.intent.getParcelableExtra<Uri>(MediaStore.EXTRA_OUTPUT)!!
        assertEquals("${app.packageName}.taken", at.authority)
        assertEquals("the right to write goes with it", at, went.intent.clipData?.getItemAt(0)?.uri)
        assertTrue(went.intent.flags and Intent.FLAG_GRANT_WRITE_URI_PERMISSION != 0)
        app.contentResolver.openOutputStream(at)!!.use { it.write(photo(2).readBytes()) }
        rule.runOnUiThread { shadowOf(rule.activity).receiveResult(went.intent, Activity.RESULT_OK, null) }
        until("the picture") { offers("Photo 1") }
        assertEquals(1, pieces.size)
    }
}
