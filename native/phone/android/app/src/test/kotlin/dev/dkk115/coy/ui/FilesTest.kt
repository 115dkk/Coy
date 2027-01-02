package dev.dkk115.coy.ui

import android.Manifest
import android.app.Activity
import android.app.Application
import android.app.Notification
import android.app.NotificationManager
import android.app.job.JobScheduler
import android.content.Intent
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.Uri
import android.os.Looper
import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.click
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ApplicationProvider
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.TestApp
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.add
import dev.dkk115.coy.core.FakeCore.Companion.file
import dev.dkk115.coy.core.FakeCore.Companion.reply
import dev.dkk115.coy.core.FakeCore.Companion.rowsAt
import dev.dkk115.coy.core.FakeCore.Companion.sent
import dev.dkk115.coy.core.FakeCore.Companion.sentFile
import dev.dkk115.coy.core.FakeCore.Companion.session
import dev.dkk115.coy.core.FakeCore.Companion.state
import dev.dkk115.coy.core.FakeSource
import dev.dkk115.coy.core.FileItem
import dev.dkk115.coy.core.FileProblem
import dev.dkk115.coy.core.FileState
import dev.dkk115.coy.core.Paired
import dev.dkk115.coy.core.SentFile
import dev.dkk115.coy.core.StuckSource
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.store.Destination
import dev.dkk115.coy.store.Piece
import dev.dkk115.coy.telling.Notifications
import dev.dkk115.coy.telling.StayService
import dev.dkk115.coy.ui.files.SendActivity
import dev.dkk115.coy.ui.files.Shared
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.shadow.api.Shadow
import org.robolectric.shadows.ShadowActivity
import org.robolectric.shadows.ShadowNetworkCapabilities
import org.robolectric.shadows.ShadowSystemClock
import java.io.ByteArrayInputStream
import java.io.File
import java.time.Duration

/** Remembers whether the list of recent apps may show an activity. */
@Implements(Activity::class)
class ActivityInRecents : ShadowActivity() {
    var shows: Boolean? = null

    @Implementation
    fun setRecentsScreenshotEnabled(enabled: Boolean) {
        shows = enabled
    }
}

/** Files in the app as it is, over a computer that a test plays. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h640dp-xhdpi")
class FilesTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private val app get() = ApplicationProvider.getApplicationContext<TestApp>()
    private lateinit var core: FakeCore

    private fun settle() = repeat(4) {
        shadowOf(Looper.getMainLooper()).idle()
        rule.waitForIdle()
    }

    private fun pause(ms: Long) {
        ShadowSystemClock.advanceBy(Duration.ofMillis(ms))
        settle()
    }

    @Before
    fun connect() {
        shadowOf(app as Application).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
        rule.runOnUiThread {
            app.book.paired["pc"] = Paired("pc", "a", "Office", 0)
            app.computers.paired(app.book.paired.getValue("pc"))
        }
        settle()
        core = app.book.cores.getValue("pc")
        core.online()
        core.sessions(add(0, session("a", "Release"), session("b", "Fonts")))
        settle()
        over(mobile = false)
    }

    /** The phone has another network now. [another]: it has another name too, and not only another price. */
    private fun over(mobile: Boolean, another: Boolean = false) {
        val manager = app.getSystemService(ConnectivityManager::class.java)
        val what = ShadowNetworkCapabilities.newInstance()
        shadowOf(what).addTransportType(if (mobile) NetworkCapabilities.TRANSPORT_CELLULAR else NetworkCapabilities.TRANSPORT_WIFI)
        // Whoever has paid for as much as they like is asked all the same.
        shadowOf(what).addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
        val network = manager.activeNetwork?.takeUnless { another } ?: Network::class.java.getDeclaredConstructor(Int::class.java).newInstance(77)
        shadowOf(manager).networkCallbacks.forEach { it.onCapabilitiesChanged(network, what) }
        settle()
    }

    private fun files(vararg items: FileItem) {
        core.files(*items)
        settle()
    }

    private val did get() = core.files.last().did
    private val notes get() = app.getSystemService(NotificationManager::class.java)

    private fun note(begins: String) = notes.activeNotifications.find { it.tag?.startsWith(begins) == true }?.notification

    private fun Notification.press(name: String) {
        actions.first { it.title == name }.actionIntent.send()
        settle()
    }

    private fun shared(name: String = "voice.m4a"): Uri = Uri.parse("content://other.app/$name").also {
        shadowOf(app.contentResolver).registerInputStreamSupplier(it) { ByteArrayInputStream("1234".toByteArray()) }
    }

    @Test
    fun `a file on mobile data is asked about at the top of the first screen, and is a quiet line after that`() {
        over(mobile = true)
        files(file("1", FileState.OFFERED, name = "film.mp4", size = 1_240_000_000))
        rule.onNodeWithText("Receive over mobile data?").assertIsDisplayed()
        pause(1_000)
        rule.onNodeWithText("Receive").performClick()
        settle()
        assertEquals(listOf("accept 1"), did)
        assertEquals(false to listOf("1"), app.fakeDesk.rules.last())
        files(file("1", FileState.MOVING, name = "film.mp4", size = 1_240_000_000, held = 340_000_000))
        rule.onNodeWithText("340\u00a0MB of 1.2\u00a0GB").assertIsDisplayed()
        rule.onNodeWithText("film.mp4").performClick()
        settle()
        rule.onNodeWithText("In progress").assertIsDisplayed()
        // The line has to have lain still under the finger.
        pause(1_000)
        rule.onNodeWithContentDescription("Pause, film.mp4").performClick()
        assertEquals("pause 1", did.last())
    }

    @Test
    fun `the notification asks the same, and its answer is kept for Wi-Fi`() {
        rule.activityRule.scenario.moveToState(Lifecycle.State.CREATED)
        over(mobile = true)
        files(file("1", FileState.OFFERED, name = "film.mp4"))
        val asks = note("files/ask/")!!
        assertEquals("Receive over mobile data?", asks.extras.getString(Notification.EXTRA_TITLE))
        assertEquals(listOf("Decline", "On Wi-Fi", "Receive"), asks.actions.map { it.title })
        asks.press("On Wi-Fi")
        assertEquals(listOf("accept 1"), did)
        assertEquals("it does not move yet", false to emptyList<String>(), app.fakeDesk.rules.last())
        files(file("1", FileState.WAITING, name = "film.mp4"))
        assertNull(note("files/ask/"))
        assertNotNull("the phone wakes the app for it", app.getSystemService(JobScheduler::class.java).getPendingJob(1))
        files(file("1", FileState.DONE, name = "film.mp4"))
        assertNull(app.getSystemService(JobScheduler::class.java).getPendingJob(1))
    }

    /** Nobody holds the app then: the agent is done, and the phone puts it to sleep as soon as it may. */
    @Test
    fun `whoever takes a file from the notification has the app held for it`() {
        rule.activityRule.scenario.moveToState(Lifecycle.State.CREATED)
        over(mobile = true)
        files(file("1", FileState.OFFERED, name = "film.mp4"))
        val phone = shadowOf(app as Application)
        generateSequence { phone.nextStartedService }.forEach { _ -> }
        note("files/ask/")!!.press("Receive")
        assertEquals(listOf("accept 1"), did)
        assertEquals(StayService::class.java.name, phone.nextStartedService?.component?.className)
    }

    @Test
    fun `a film stops before anything goes on over mobile data`() {
        files(file("1", FileState.MOVING, name = "film.mp4"))
        val said = app.fakeDesk.rules
        assertEquals(true, said.last().first)
        core.onNetwork = { assertEquals(false to emptyList<String>(), said.last()) }
        core.asked.clear()
        over(mobile = true, another = true)
        assertTrue("network" in core.asked)
    }

    @Test
    fun `with a lock on the app a notification asks nothing past it and names nothing on a locked phone`() {
        rule.runOnUiThread { app.lock.set(true) }
        rule.activityRule.scenario.moveToState(Lifecycle.State.CREATED)
        over(mobile = true)
        files(file("1", FileState.OFFERED, name = "salaries.xlsx"))
        assertNull(note("files/ask/")!!.actions)
        app.sendBroadcast(Intent(Intent.ACTION_SCREEN_OFF))
        settle()
        assertFalse("salaries" in note("files/ask/")!!.extras.toString())
    }

    @Test
    fun `a file that has come is opened from its notification, and an app is installed`() {
        rule.activityRule.scenario.moveToState(Lifecycle.State.CREATED)
        files(file("1", FileState.MOVING, name = "coy.apk"))
        files(file("1", FileState.DONE, name = "coy.apk", place = "content://media/external_primary/downloads/7"))
        note("files/came/")!!.press("Install")
        val opened = generateSequence { shadowOf(app as Application).nextStartedActivity }.first { it.action == Intent.ACTION_VIEW }
        assertEquals("application/vnd.android.package-archive", opened.type)
        assertTrue(opened.flags and Intent.FLAG_GRANT_READ_URI_PERMISSION != 0)
    }

    @Test
    fun `one notification stands for all that is on its way, and pauses it`() {
        files(file("1", FileState.MOVING, name = "film.mp4", size = 1_000, held = 250), file("2", FileState.WAITING, size = 1_000))
        val all = app.stayingNotification()
        assertEquals("2 files", all.extras.getString(Notification.EXTRA_TITLE))
        assertEquals(125, all.extras.getInt(Notification.EXTRA_PROGRESS))
        all.press("Pause")
        assertEquals(listOf("pause 1", "pause 2"), did.sorted())
        files(file("1", FileState.PAUSED, name = "film.mp4", size = 1_000, held = 250))
        assertFalse(
            "what is paused is not on its way",
            all.extras.getString(Notification.EXTRA_TITLE) == app.stayingNotification().extras.getString(Notification.EXTRA_TITLE),
        )
    }

    @Test
    fun `a file of a conversation stands at its field, can be taken out, and is named in the message`() {
        rule.onNodeWithText("Release").performClick()
        settle()
        core.rows("a", rowsAt(0, 0, reply("1", "Hello there")), state = state())
        rule.runOnUiThread { app.pieces.add(SessionRef("pc", "a"), listOf(Piece("1", "voice.m4a"), Piece("2", "wrong.jpg"))) }
        files(file("1", FileState.DONE, comes = false, name = "voice (2).m4a"), file("2", FileState.MOVING, comes = false, name = "wrong.jpg", held = 500))
        rule.onNodeWithText("50%").assertIsDisplayed()
        over(mobile = true)
        rule.onNodeWithText("Paused").assertIsDisplayed()
        over(mobile = false)
        rule.onNodeWithContentDescription("Take out of the message, wrong.jpg").performClick()
        settle()
        assertEquals("it was wanted for this message alone", listOf("cancel 2"), did)
        rule.onNode(hasSetTextAction()).performTextInput("Write this down")
        settle()
        rule.onNodeWithContentDescription("Send").performClick()
        rule.waitUntil(5_000) {
            settle()
            core.asked.any { it.startsWith("send") }
        }
        assertEquals("send a Write this down\n\n`./voice (2).m4a`", core.asked.last { it.startsWith("send") })
    }

    @Test
    fun `what is shared goes to the conversation of a moment ago, held by the service, and the person is back at once`() {
        app.lastTalks.seen(dev.dkk115.coy.model.SessionRef("pc", "b"))
        val at = shared()
        val intent = Intent(Intent.ACTION_SEND, null, app, SendActivity::class.java).setType("audio/mp4").putExtra(Intent.EXTRA_STREAM, at)
        val sheet = Robolectric.buildActivity(SendActivity::class.java, intent).setup()
        settle()
        rule.onNodeWithContentDescription("Where to send, Fonts").assertIsDisplayed()
        rule.onNodeWithText("Send").performClick()
        settle()
        assertTrue(sheet.get().isFinishing)
        rule.waitUntil(5_000) {
            settle()
            core.files.last().sent.isNotEmpty()
        }
        val sent = core.files.last().sent.single()
        assertEquals("b", sent.session)
        assertEquals("without a word it lies in the field of the conversation", listOf(sent.id), app.pieces.all.value.values.single().map { it.id })
        val service =
            generateSequence { shadowOf(app as Application).nextStartedService }.first {
                it.component?.className == StayService::class.java.name &&
                    it.clipData != null
            }
        assertEquals(at, service.clipData?.getItemAt(0)?.uri)
        assertTrue(service.flags and Intent.FLAG_GRANT_READ_URI_PERMISSION != 0)
    }

    /** Opens the conversation "Release", in which an agent has sent these files. */
    private fun card(vararg files: SentFile, here: Boolean = true) {
        rule.onNodeWithText("Release").performClick()
        settle()
        core.rows("a", rowsAt(0, 0, sent("s", *files, here = here), reply("1", "Here they are")), state = state())
        // The cells are made on another thread.
        rule.waitUntil(5_000) {
            settle()
            rule.onAllNodesWithText(files[0].name, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()
        }
        // A card that has just come takes no touch.
        pause(1_000)
    }

    private fun shows(text: String) = rule.onAllNodesWithText(text, substring = true, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()

    @Test
    fun `the card of what an agent sent asks about mobile data right there, for its own files alone`() {
        over(mobile = true)
        files(
            file("1", FileState.OFFERED, name = "film.mp4", size = 1_240_000_000),
            file("2", FileState.OFFERED, name = "plan.txt", size = 35),
            file("x", FileState.OFFERED, name = "of-another-call.zip", size = 5),
        )
        card(sentFile("film.mp4", "1", size = 1_240_000_000), sentFile("plan.txt", "2", size = 35))
        assertTrue("a small size has a space too", shows("35\u00a0B"))
        rule.onNodeWithText("Receive over mobile data?").assertIsDisplayed()
        rule.onNodeWithText("Receive").performTouchInput { click() }
        settle()
        assertEquals(listOf("accept 1", "accept 2"), did.sorted())
        assertEquals(false to listOf("1", "2"), app.fakeDesk.rules.last())
        files(
            file("1", FileState.MOVING, name = "film.mp4", size = 1_240_000_000, held = 340_000_000),
            file("2", FileState.WAITING, name = "plan.txt", size = 35),
        )
        assertFalse(shows("Receive over mobile data?"))
        assertTrue(shows("340\u00a0MB of 1.2\u00a0GB") && shows("Waiting for its turn"))
        pause(1_000)
        rule.onNodeWithContentDescription("Pause, film.mp4").performClick()
        assertEquals("pause 1", did.last())
    }

    @Test
    fun `a file that has landed is opened from its card, and one that is gone is said to be`() {
        files(file("1", FileState.DONE, name = "coy.apk", place = "content://media/external_primary/downloads/7"))
        shadowOf(app.contentResolver).registerInputStream(Uri.parse("content://media/external_primary/downloads/7"), ByteArrayInputStream(ByteArray(1)))
        card(sentFile("coy.apk", "1"), sentFile("notes.txt", "2"))
        assertTrue("the computer knows nothing of the other any more", shows("The outcome is no longer on record."))
        rule.onNodeWithText("Install").performClick()
        rule.waitUntil(5_000) {
            settle()
            shows("The file isn’t there any more") || shadowOf(app as Application).peekNextStartedActivity() != null
        }
        rule.onNodeWithContentDescription("More for this file, coy.apk").performClick()
        settle()
        rule.onNodeWithText("Share").assertIsDisplayed()
        assertFalse("that is for the page with the list", shows("Remove from the list"))
    }

    @Test
    fun `one that failed is tried again from the card, and one that was refused is only said to be`() {
        val failed = file("1", FileState.FAILED, name = "a.zip", why = FileProblem.NO_SPACE)
        files(failed, file("2", FileState.REFUSED, name = "b.zip"), file("3", FileState.FAILED, name = "c.zip", why = FileProblem.CHANGED))
        card(sentFile("a.zip", "1"), sentFile("b.zip", "2"), sentFile("c.zip", "3"))
        assertTrue(shows("Declined") && shows("The file was changed on the computer."))
        rule.onNodeWithText("Try again").performClick()
        assertEquals("the one whose file has changed has no such button", listOf("resume 1"), did)
    }

    @Test
    fun `of the files for another phone the card says which they are and offers nothing`() {
        files()
        card(sentFile("a.zip", "1"), sentFile("dist", kept = "folder", size = null), here = false)
        assertTrue(shows("Send to phone, Pixel") && shows("Folders cannot be sent.") && shows("look on the phone (Pixel)"))
        assertFalse("it was never told of them", shows("The outcome is no longer on record."))
        for (act in listOf("Pause", "Receive", "Open file", "Cancel", "Try again")) {
            assertEquals(act, 0, rule.onAllNodesWithText(act).fetchSemanticsNodes().size)
        }
    }

    @Test
    fun `what is still got ready is given up as a whole`() {
        val slow = Robolectric.setupContentProvider(StuckSource::class.java, FakeSource.AUTHORITY)
        val at = List(3) { FakeSource.of(File(app.cacheDir, "$it.jpg").apply { writeText("a picture") }) }
        val ref = SessionRef("pc", "a")
        rule.runOnUiThread { app.send(Destination("pc", ref), at, emptyMap(), "", share = true, metered = false) }
        settle()
        assertEquals(3, app.pieces.of(ref).size)
        rule.runOnUiThread { app.going.value = Place.Files("pc") }
        settle()
        rule.onNodeWithText("Preparing files").assertIsDisplayed()
        pause(1_000)
        rule.onNodeWithText("Cancel").performTouchInput { click() }
        settle()
        assertFalse(shows("Preparing files"))
        assertTrue("no message speaks of them any more", app.pieces.of(ref).isEmpty())
        slow.until.countDown()
        repeat(20) {
            Thread.sleep(20)
            settle()
        }
        assertTrue(core.files.last().sent.isEmpty())
    }

    private fun box(says: String) = rule.onNodeWithContentDescription(says).fetchSemanticsNode().boundsInWindow

    /** Puts a finger on the screen where [says] stands for a screen reader, as the lab does it, for 60 ms. */
    private fun touch(says: String) {
        val at = box(says).center
        val down = SystemClock.uptimeMillis()
        for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
            rule.runOnUiThread {
                val event = MotionEvent.obtain(down, SystemClock.uptimeMillis(), action, at.x, at.y, 0).apply { source = InputDevice.SOURCE_TOUCHSCREEN }
                rule.activity.window.decorView.dispatchTouchEvent(event)
            }
            pause(60)
        }
    }

    /** The page is open while the computer is away. When that is back, one file arrives and the others turn out to be paused. */
    @Test
    @Config(qualifiers = "ko-rKR-w411dp-h914dp-420dpi")
    fun `the button of a file takes the finger that comes down in its middle`() {
        core.away()
        files(file("n", FileState.UNHEARD, comes = false, name = "note.txt"), file("r", FileState.WAITING, comes = false, name = "recording.wav"))
        rule.onNodeWithText("파일 2개").performClick()
        settle()
        pause(1_000)
        core.online()
        settle()
        files(
            file("n", FileState.DONE, comes = false, name = "note.txt", size = 37),
            file("b", FileState.PAUSED, name = "build.apk", size = 134_000_000, held = 2_800_000),
            file("r", FileState.PAUSED, comes = false, name = "recording.wav", size = 134_000_000, held = 1_500_000),
        )
        pause(2_000)
        for (name in listOf("recording.wav", "build.apk")) {
            val (goesOn, more) = box("재개, $name") to box("이 파일의 다른 작업, $name")
            assertTrue("$goesOn lies under $more", goesOn.right <= more.left)
        }
        touch("재개, recording.wav")
        assertEquals(listOf("resume r"), did)
        touch("재개, build.apk")
        assertEquals(listOf("resume r", "resume b"), did)
    }

    private fun sharing(at: Uri) = Intent(Intent.ACTION_SEND, null, app, SendActivity::class.java).setType("audio/mp4").putExtra(Intent.EXTRA_STREAM, at)

    @Test
    fun `a tap too many sends nothing twice`() {
        val sheet = Robolectric.buildActivity(SendActivity::class.java, sharing(shared())).setup()
        settle()
        val send = rule.onNodeWithText("Send").fetchSemanticsNode().config[SemanticsActions.OnClick].action!!
        rule.runOnUiThread { assertEquals(listOf(true, true), List(2) { send() }) }
        rule.waitUntil(5_000) {
            settle()
            core.files.last().sent.isNotEmpty()
        }
        pause(1_000)
        assertEquals(1, core.files.last().sent.size)
        assertTrue(sheet.get().isFinishing)
    }

    /** The app was started by the share, and finds the computers one after the other. */
    @Test
    fun `the sheet does not change its mind about the computer once one is there`() {
        rule.runOnUiThread {
            app.book.paired["laptop"] = Paired("laptop", "b", "Laptop", 0)
            app.computers.paired(app.book.paired.getValue("laptop"))
        }
        settle()
        val laptop = app.book.cores.getValue("laptop")
        core.away()
        Robolectric.buildActivity(SendActivity::class.java, sharing(shared())).setup()
        settle()
        rule.onNodeWithContentDescription("Computer to send to, Office").assertIsDisplayed()
        laptop.online()
        laptop.sessions(add(0, session("z", "Notes")))
        settle()
        rule.onNodeWithContentDescription("Computer to send to, Laptop").assertIsDisplayed()
        core.online()
        settle()
        rule.onNodeWithContentDescription("Computer to send to, Laptop").assertIsDisplayed()
    }

    @Test
    @Config(shadows = [ActivityInRecents::class])
    fun `with a lock on the app the sheet is not among the recent ones either`() {
        app.lock.set(true)
        val sheet = Robolectric.buildActivity(SendActivity::class.java, sharing(shared())).setup()
        settle()
        assertEquals(false, Shadow.extract<ActivityInRecents>(sheet.get()).shows)
    }

    @Test
    fun `the app is in sight for as long as one of its screens is`() {
        app.lock.set(true)
        // The sheet comes over the app and goes, and an hour later once more.
        app.came()
        app.went()
        pause(60 * 60_000)
        app.came()
        assertFalse(app.lock.closed.value)
    }

    @Test
    fun `the notification for what is on its way loses the name with the lock of the phone`() {
        rule.runOnUiThread { app.lock.set(true) }
        rule.activityRule.scenario.moveToState(Lifecycle.State.CREATED)
        files(file("1", FileState.WAITING, name = "salaries.xlsx"))
        val service = Robolectric.buildService(StayService::class.java).create().startCommand(0, 1)
        pause(1_100)

        fun shown() = notes.activeNotifications.first { it.id == Notifications.STAYING && it.tag == null }.notification
        assertTrue("salaries" in shown().extras.toString())
        assertEquals("the phone may lock before anybody writes it anew", Notification.VISIBILITY_SECRET, shown().visibility)
        app.sendBroadcast(Intent(Intent.ACTION_SCREEN_OFF))
        pause(1_100)
        assertFalse("salaries" in shown().extras.toString())
        service.destroy()
    }

    @Test
    fun `a card that is about one more file now takes no tap that was meant for the one before`() {
        over(mobile = true)
        files(file("1", FileState.OFFERED, name = "plan.txt"))
        pause(1_000)
        files(file("2", FileState.OFFERED, name = "film.mp4", size = 3_000_000_000), file("1", FileState.OFFERED, name = "plan.txt"))
        rule.onNodeWithText("Receive").performTouchInput { click() }
        settle()
        assertTrue(did.isEmpty())
        pause(1_000)
        rule.onNodeWithText("Receive").performTouchInput { click() }
        settle()
        assertEquals(listOf("accept 1", "accept 2"), did.sorted())
    }

    @Test
    fun `what another app hands over is taken for no more than it is`() {
        fun of(intent: Intent) = Shared.of(intent, "dev.dkk115.coy")
        val (one, two) = shared("1") to shared("2")
        assertEquals(listOf(one), of(Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_STREAM, one).putExtra(Intent.EXTRA_TEXT, "a title"))?.files)
        assertEquals("", of(Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_STREAM, one).putExtra(Intent.EXTRA_TEXT, "a title"))?.words)
        val several = Intent(Intent.ACTION_SEND_MULTIPLE).putParcelableArrayListExtra(Intent.EXTRA_STREAM, arrayListOf(one, two, one))
        assertEquals(listOf(one, two), of(several)?.files)
        assertEquals("https://coy.dev", of(Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_TEXT, "https://coy.dev"))?.words)
        assertNull(of(Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_STREAM, Uri.parse("file:///data/data/dev.dkk115.coy/files/outbox.json"))))
        assertNull(of(Intent(Intent.ACTION_VIEW).putExtra(Intent.EXTRA_STREAM, one)))
    }

    @Test
    fun `a share for the downloads belongs to no message`() {
        rule.runOnUiThread { app.send(Destination("pc", null), listOf(shared()), emptyMap(), "a word that nobody would read", share = true, metered = false) }
        rule.waitUntil(5_000) {
            settle()
            core.files.last().sent.isNotEmpty()
        }
        assertNull(core.files.last().sent.single().session)
        assertTrue(app.pieces.all.value.isEmpty() && app.outbox.all.value.isEmpty())
    }
}
