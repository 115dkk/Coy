package dev.dkk115.coy.telling

import android.Manifest
import android.app.KeyguardManager
import android.app.Notification
import android.app.NotificationManager
import android.content.Intent
import android.os.Looper
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ApplicationProvider
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.TestApp
import dev.dkk115.coy.core.Answer
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.add
import dev.dkk115.coy.core.FakeCore.Companion.cut
import dev.dkk115.coy.core.FakeCore.Companion.session
import dev.dkk115.coy.core.Paired
import dev.dkk115.coy.core.PhoneFailure
import dev.dkk115.coy.core.PhoneUpdate
import dev.dkk115.coy.core.Request
import dev.dkk115.coy.core.RequestKind
import dev.dkk115.coy.model.Failure
import dev.dkk115.coy.model.FileRef
import dev.dkk115.coy.model.HowFar
import dev.dkk115.coy.model.Parcel
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.Stage
import dev.dkk115.coy.model.UsedUp
import kotlinx.coroutines.CompletableDeferred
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
import java.time.Duration
import java.time.ZoneId
import java.time.ZonedDateTime

/** The notifications as the phone gets them, from the app as it is. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h640dp-xhdpi")
class NotificationsTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private val app get() = ApplicationProvider.getApplicationContext<TestApp>()
    private val manager get() = app.getSystemService(NotificationManager::class.java)
    private lateinit var core: FakeCore

    private fun settle() = repeat(3) {
        shadowOf(Looper.getMainLooper()).idle()
        rule.waitForIdle()
    }

    private fun later(seconds: Long) = shadowOf(Looper.getMainLooper()).idleFor(Duration.ofSeconds(seconds))

    @Before
    fun connect() {
        shadowOf(app).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
        rule.runOnUiThread {
            app.book.paired["pc"] = Paired("pc", "a", "Office", 0)
            app.computers.paired(app.book.paired.getValue("pc"))
        }
        settle()
        core = app.book.cores.getValue("pc")
        core.online()
        core.sessions(add(0, session("a", "Release", working = true)))
        settle()
    }

    private fun away() {
        rule.activityRule.scenario.moveToState(Lifecycle.State.CREATED)
        settle()
    }

    private fun asks(command: String) {
        core.tell(PhoneUpdate.Requests(listOf(Request("r", "a", RequestKind.Tool("shell", command, null, null, null), "It makes the release.", "/w", 0, null))))
        settle()
    }

    private fun hanging() = manager.activeNotifications.filter { it.tag != null }.map { it.notification }

    private fun Notification.words() = listOf(Notification.EXTRA_TITLE, Notification.EXTRA_TEXT, Notification.EXTRA_BIG_TEXT, Notification.EXTRA_SUB_TEXT)
        .mapNotNull { extras.getCharSequence(it)?.toString() }
        .joinToString("\n")

    private fun Notification.buttons() = actions.orEmpty().map { it.title.toString() }

    @Test
    fun `a short command can be allowed there, and the notification says what became of it`() {
        away()
        asks("npm test")
        val note = hanging().single()
        assertTrue(note.words(), "npm test" in note.words() && "Release" in note.words())
        assertEquals(listOf("Deny", "Allow"), note.buttons())
        assertTrue("whoever finds the phone lying there allows nothing", note.actions[1].isAuthenticationRequired)
        note.actions[1].actionIntent.send()
        settle()
        assertEquals(listOf("r" to Answer.Allow), core.answers)
        assertTrue(hanging().single().words().startsWith("Allowed"))
        assertTrue("and takes itself away", hanging().single().timeoutAfter > 0)
    }

    @Test
    fun `a button after the request is over changes nothing and says so`() {
        away()
        asks("npm test")
        core.onAnswer = { throw PhoneFailure.NotAsked() }
        hanging().single().actions[1].actionIntent.send()
        settle()
        assertTrue(hanging().single().words(), "already settled" in hanging().single().words())
        assertEquals(emptyList<String>(), hanging().single().buttons())
    }

    @Test
    fun `an answer that waits for the connection says so, and holds the app until it has arrived`() {
        core.sessions(cut(0, 1, session("a", "Release")))
        away()
        asks("npm test")
        core.away()
        settle()
        shadowOf(app).clearStartedServices()
        val held = CompletableDeferred<Unit>()
        core.onAnswer = { held.await() }
        hanging().single().actions[1].actionIntent.send()
        settle()
        val words = hanging().single().words()
        assertTrue(words, "Will be delivered when connected" in words && "Allowed" !in words)
        assertTrue("it stays until there is something to say", hanging().single().timeoutAfter == 0L)
        assertNotNull("nothing else goes on there", shadowOf(app).nextStartedService)
        held.complete(Unit)
        settle()
        assertTrue(hanging().single().words(), hanging().single().words().startsWith("Allowed"))
    }

    @Test
    fun `what does not fit on its one line is opened and not allowed`() {
        away()
        for (long in listOf("git fetch && npm ci && npm test && rm -rf ~/work", "ls\nrm -rf ~/work")) {
            asks(long)
            assertEquals(long, listOf("View in full"), hanging().single().buttons())
            assertTrue("all of it can be read when it is opened up", "rm -rf ~/work" in hanging().single().words())
            core.tell(PhoneUpdate.Requests(emptyList()))
            settle()
            assertTrue("it was settled elsewhere", hanging().isEmpty())
        }
    }

    @Test
    fun `with a lock on the app nothing is allowed past it, and a locked phone tells no word`() {
        rule.runOnUiThread { app.lock.set(true) }
        away()
        asks("npm test")
        assertEquals(listOf("View in full"), hanging().single().buttons())
        assertEquals("also when the app is ended before the phone locks", Notification.VISIBILITY_SECRET, hanging().single().visibility)
        shadowOf(app.getSystemService(KeyguardManager::class.java)).setIsDeviceLocked(true)
        app.sendBroadcast(Intent(Intent.ACTION_SCREEN_OFF))
        settle()
        val words = hanging().single().words()
        assertFalse(words, "npm" in words || "Release" in words || "Office" in words)
        assertEquals(emptyList<String>(), hanging().single().buttons())
        app.sendBroadcast(Intent(Intent.ACTION_USER_PRESENT))
        settle()
        assertTrue("npm test" in hanging().single().words())
    }

    @Test
    fun `without one the locked phone gets a version without words, for whoever wants that`() {
        away()
        asks("npm test")
        val note = hanging().single()
        assertEquals(Notification.VISIBILITY_PRIVATE, note.visibility)
        assertFalse("npm" in note.publicVersion.words())
    }

    @Test
    fun `a tap leads to the request`() {
        away()
        asks("npm test")
        val intent = shadowOf(hanging().single().contentIntent).savedIntent
        rule.activityRule.scenario.moveToState(Lifecycle.State.RESUMED)
        rule.activityRule.scenario.onActivity { activity ->
            MainActivity::class.java.getDeclaredMethod("onNewIntent", Intent::class.java).apply { isAccessible = true }.invoke(activity, intent)
        }
        settle()
        rule.onNodeWithText("Allow just once").assertIsDisplayed()
        assertTrue("it is before their eyes now", hanging().isEmpty())
    }

    @Test
    fun `the service holds while it works, and ends after that`() {
        assertNull("the app is in sight", shadowOf(app).nextStartedService)
        away()
        assertEquals(StayService::class.java.name, shadowOf(app).nextStartedService?.component?.className)
        val service = Robolectric.buildService(StayService::class.java).create().startCommand(0, 1)
        settle()
        assertNotNull(shadowOf(service.get()).lastForegroundNotification)
        assertTrue(shadowOf(service.get()).lastForegroundNotification.words(), "Office" in shadowOf(service.get()).lastForegroundNotification.words())
        assertFalse(shadowOf(service.get()).isStoppedBySelf)
        core.sessions(cut(0, 1, session("a", "Release")))
        settle()
        assertFalse("the next task may begin right after", shadowOf(service.get()).isStoppedBySelf)
        later(20)
        assertTrue(shadowOf(service.get()).isStoppedBySelf)
        service.destroy()
    }

    @Test
    fun `whoever wants to stay connected is after the phone has started`() {
        core.sessions(cut(0, 1, session("a", "Release")))
        settle()
        away()
        assertNull("nothing goes on", shadowOf(app).nextStartedService)
        app.sendBroadcast(Intent(app, StartReceiver::class.java).setAction(Intent.ACTION_BOOT_COMPLETED))
        settle()
        assertNull("nobody asked for it", shadowOf(app).nextStartedService)
        rule.runOnUiThread { app.keepConnected(true) }
        assertNotNull(shadowOf(app).nextStartedService)
        app.sendBroadcast(Intent(app, StartReceiver::class.java).setAction(Intent.ACTION_BOOT_COMPLETED))
        settle()
        assertNotNull(shadowOf(app).nextStartedService)
    }

    @Test
    fun `several facts are listed with a comma`() {
        val came = Parcel(FileRef("pc", "1"), comes = true, name = "app.apk", size = 47_900_000, stage = Stage.Done)
        val notes = Notifications(app, { false }, { false })
        val texts = listOf(notes.drawn(FileNote.Came("pc", listOf(came), null)), notes.staying(Stay(listOf("Office" to true), working = 3, waiting = 2)))
        for (text in texts.map { it.extras.getCharSequence(Notification.EXTRA_TEXT).toString() }) {
            assertTrue(text, Regex("[^,]+, [^,]+").matches(text) && '\u00b7' !in text)
        }
    }

    private fun Notification.says(key: String) = extras.getCharSequence(key)?.toString()

    @Test
    fun `what a limit has stopped says when it goes on, or that it has stopped`() {
        fun at(day: Int, hour: Int) = ZonedDateTime.of(2026, 12, day, hour, 10, 0, 0, ZoneId.systemDefault()).toInstant().toEpochMilli()

        fun texts(goesOnAt: Long?, limit: UsedUp? = UsedUp("Claude", at(25, 18)), veiled: Boolean = false): List<String?> {
            val note = Note.Failed(SessionRef("pc", "a"), "Release", null, Failure("Server error.", null, null, limit), goesOnAt)
            val drawn = Notifications(app, { false }, { veiled }) { at(25, 14) }.drawn(note)
            return listOf(Notification.EXTRA_TITLE, Notification.EXTRA_TEXT, Notification.EXTRA_BIG_TEXT).map { drawn.says(it)?.replace('\u00a0', ' ') }
        }
        val reached = "You reached the Claude usage limit."
        assertEquals(listOf("Release", "Continues at 6:10 PM", "Continues at 6:10 PM\n$reached"), texts(at(25, 18)))
        // It hangs there still when tomorrow has come.
        assertEquals("Continues Saturday at 2:10 AM", texts(at(26, 2))[1])
        assertEquals(listOf("Release", reached, "$reached\nResets at 6:10 PM."), texts(null))
        assertEquals(listOf("Task stopped at a usage limit", null, null), texts(at(25, 18), veiled = true))
        assertEquals(listOf("Task failed", null, null), texts(null, limit = null, veiled = true))
    }

    @Test
    fun `what works alone says how far it is, and its words only where they may stand`() {
        val stay = Stay(listOf("Office" to true), working = 1, waiting = 0, task = Stay.Task("Release", HowFar(2, 7, "Write the notes")))
        val open = Notifications(app, { false }, { false }).staying(stay)
        assertEquals("Release" to "2/7, Write the notes", open.says(Notification.EXTRA_TITLE) to open.says(Notification.EXTRA_TEXT))
        assertEquals(2 to 7, open.extras.getInt(Notification.EXTRA_PROGRESS) to open.extras.getInt(Notification.EXTRA_PROGRESS_MAX))
        assertEquals(Notification.VISIBILITY_PRIVATE, open.visibility)
        val without = listOf(open.publicVersion, Notifications(app, { true }, { false }).staying(stay), Notifications(app, { true }, { true }).staying(stay))
        for (note in without) {
            val words = listOf(Notification.EXTRA_TITLE, Notification.EXTRA_TEXT).map { note.says(it).orEmpty() }
            assertTrue("$words", words.none { "Release" in it || "Write" in it } && words[1].endsWith("Steps done: 2 of 7"))
            assertEquals(2, note.extras.getInt(Notification.EXTRA_PROGRESS))
            assertNull(note.publicVersion)
        }
        assertEquals("the same channel, or the person would be asked anew", manager.getNotificationChannel(open.channelId).id, without[0].channelId)
        val more = Notifications(app, { false }, { false }).staying(stay.copy(working = 2, task = null))
        assertEquals("there is no bar for two", 0, more.extras.getInt(Notification.EXTRA_PROGRESS_MAX))
    }
}
