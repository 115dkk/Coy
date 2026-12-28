package dev.dkk115.coy.store

import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.snapshots.Snapshot
import dev.dkk115.coy.core.Cores
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.forever
import dev.dkk115.coy.core.FakeCore.Companion.person
import dev.dkk115.coy.core.FakeCore.Companion.rowsAt
import dev.dkk115.coy.core.FakeCore.Companion.state
import dev.dkk115.coy.core.PhoneFailure
import dev.dkk115.coy.core.WaitingMessage
import dev.dkk115.coy.model.ModelChoice
import dev.dkk115.coy.model.RequestRef
import dev.dkk115.coy.model.SessionRef
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** `org.json` is Android's: hence Robolectric. */
@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], application = android.app.Application::class)
class StoresTest {
    @get:Rule val folder = TemporaryFolder()

    private val a = SessionRef("home", "a")
    private val b = SessionRef("home", "b")

    private fun TestScope.drafts() = Drafts(folder.root.resolve("drafts"), backgroundScope, StandardTestDispatcher(testScheduler))

    private fun TestScope.type(drafts: Drafts, ref: SessionRef, text: String) {
        drafts.message(ref).setTextAndPlaceCursorAtEnd(text)
        Snapshot.sendApplyNotifications()
        runCurrent()
    }

    @Test
    fun `what was typed outlives an app that is killed without a word`() = runTest {
        val before = drafts()
        type(before, a, "Fix the")
        type(before, a, "Fix the 테스트\nplease")
        type(before, b, "Other")
        advanceTimeBy(300)
        val after = drafts()
        assertEquals("Fix the 테스트\nplease", after.message(a).text.toString())
        assertEquals("each session has its own", "Other", after.message(b).text.toString())
        assertEquals("", after.task().text.toString())
        assertEquals("", after.answer(RequestRef("home", "a"), 0).text.toString())
    }

    @Test
    fun `questions beside a task live in their own draft and return before newer words`() = runTest {
        val drafts = drafts()
        type(drafts, a, "main")
        drafts.sideChat(a).setTextAndPlaceCursorAtEnd("why?")
        Snapshot.sendApplyNotifications()
        advanceTimeBy(300)
        val again = drafts()
        assertEquals("", again.sideChat(b).text.toString())
        assertEquals("", again.sideChat(SessionRef("work", "a")).text.toString())
        val question = again.sideChat(a).take()
        assertEquals("why?", question)
        again.sideChat(a).setTextAndPlaceCursorAtEnd("more")
        again.sideChat(a).giveBack(question)
        again.keep()
        assertEquals("why?\n\nmore", drafts().sideChat(a).text.toString())
        assertEquals("main", drafts().message(a).text.toString())
        again.forget("home")
        runCurrent()
        assertEquals("", drafts().sideChat(a).text.toString())
    }

    @Test
    fun `what was written last is not undone by a moment that passes late`() = runTest {
        val before = drafts()
        type(before, a, "Fix the")
        // Typed on, and nobody has heard of it yet when the app leaves the screen.
        before.message(a).setTextAndPlaceCursorAtEnd("Fix the tests")
        before.keep()
        advanceTimeBy(300)
        assertEquals("Fix the tests", drafts().message(a).text.toString())
    }

    @Test
    fun `leaving the screen writes at once, and a message that was sent leaves nothing`() = runTest {
        val before = drafts()
        type(before, a, "now")
        before.keep()
        assertEquals("now", drafts().message(a).text.toString())
        assertEquals("now", before.message(a).take())
        before.keep()
        assertEquals("", drafts().message(a).text.toString())
        assertTrue(folder.root.resolve("drafts").walk().none { it.isFile })
    }

    @Test
    fun `what was typed for a computer goes with it, and nothing else does`() = runTest {
        val drafts = drafts()
        type(drafts, a, "for home")
        type(drafts, SessionRef("work", "a"), "for work")
        drafts.task().setTextAndPlaceCursorAtEnd("for any")
        drafts.keep()
        val open = drafts.message(a)
        drafts.forget("home")
        // A screen that still stands there leaves, and the app is put away.
        advanceTimeBy(300)
        drafts.keep()
        assertEquals("", open.text.toString())
        val after = drafts()
        assertEquals("", after.message(a).text.toString())
        assertEquals("for work", after.message(SessionRef("work", "a")).text.toString())
        assertEquals("for any", after.task().text.toString())
    }

    @Test
    fun `a message that comes back stands before what was typed meanwhile`() = runTest {
        val drafts = drafts()
        type(drafts, a, "and this")
        drafts.giveBack(a, "do that")
        assertEquals("do that\n\nand this", drafts.message(a).text.toString())
        drafts.giveBack(b, "do that")
        assertEquals("do that", drafts.message(b).text.toString())
    }

    private val core = FakeCore()

    private fun TestScope.cores() = Cores(backgroundScope) { 1_000 }.also { it.add("home", "Home", way = core.way) }.also { runCurrent() }

    private fun TestScope.outbox(cores: Cores) = Outbox(folder.root.resolve("outbox.json"), cores, backgroundScope, {
        1_000
    }, StandardTestDispatcher(testScheduler))

    private fun sent() = core.asked.filter { it.startsWith("send") || it.startsWith("start") }

    @Test
    fun `a message waits for the connection, in its order, and can be taken back until then`() = runTest {
        val cores = cores()
        val box = outbox(cores)
        box.send(a, "one")
        val two = box.send(a, "two")
        box.send(a, "three")
        runCurrent()
        assertEquals(emptyList<String>(), sent())
        assertTrue(box.all.value.all { it.state == Outgoing.State.Waiting })
        assertEquals("two", box.takeBack(two))
        assertNull(box.takeBack(two))
        core.online()
        runCurrent()
        assertEquals(listOf("send a one", "send a three"), sent())
        assertTrue(box.all.value.all { it.state == Outgoing.State.Arrived })
    }

    @Test
    fun `nothing waits for a computer that is gone`() = runTest {
        val cores = cores()
        val box = outbox(cores)
        box.send(a, "one")
        box.start("home", null, "a task")
        box.start("work", null, "another")
        runCurrent()
        box.forget("home")
        assertEquals(listOf("another"), box.all.value.map { it.text })
        core.online()
        runCurrent()
        assertEquals(emptyList<String>(), sent())
    }

    @Test
    fun `what was on its way when the app was killed goes again under its name, and in its order`() = runTest {
        val cores = cores()
        val before = outbox(cores)
        before.send(a, "waits")
        runCurrent()
        core.onSend = { _, _ -> forever() }
        core.online()
        runCurrent()
        core.away()
        before.send(b, "later")
        runCurrent()

        val again = FakeCore()
        val fresh = Cores(backgroundScope) { 1_000 }.also { it.add("home", "Home", way = again.way) }
        runCurrent()
        val after = outbox(fresh)
        assertEquals(listOf(Outgoing.State.Unsure, Outgoing.State.Waiting), after.all.value.map { it.state })
        again.online()
        runCurrent()
        assertEquals(listOf("send a waits", "send b later"), again.asked.filter { it.startsWith("send") })
        assertEquals("the computer runs one name once", core.names.single(), again.names.first())
        assertTrue(after.all.value.all { it.state == Outgoing.State.Arrived })
    }

    @Test
    fun `a task that waits for its computer keeps what the person chose for it when the app is killed`() = runTest {
        val opus = ModelChoice("anthropic", "opus", "high")
        val before = outbox(cores())
        before.start("home", null, "on opus", model = opus, ultracode = true)
        before.start("home", null, "as the computer has it")
        runCurrent()

        val again = FakeCore().apply { onStart = { _, _ -> forever() } }
        val fresh = Cores(backgroundScope) { 1_000 }.also { it.add("home", "Home", way = again.way) }
        runCurrent()
        assertEquals(listOf(opus, null), outbox(fresh).all.value.map { it.model })
        again.online()
        runCurrent()
        assertEquals(listOf("opus", null), again.startedOn.map { it?.model })
        assertEquals(listOf(true, null), again.startedWith)
    }

    @Test
    fun `a message that nobody knows about is sent under its name until the computer says something`() = runTest {
        val cores = cores()
        val box = outbox(cores)
        core.online()
        core.onSend = { _, _ -> throw PhoneFailure.Unknown("n") }
        val id = box.send(a, "one")
        box.send(a, "two")
        runCurrent()
        assertEquals("the second waits for the first", listOf("send a one"), sent())
        assertEquals(Outgoing.State.Unsure, box.all.value.first().state)
        advanceTimeBy(10_000)
        runCurrent()
        assertTrue("it has tried again", core.names.size > 1)
        core.onSend = { _, _ -> }
        box.again(id)
        runCurrent()
        assertEquals("all of it was one message", 2, core.names.distinct().size)
        assertTrue(box.all.value.all { it.state == Outgoing.State.Arrived })
    }

    @Test
    fun `the same words are another message, and so is one that was refused`() = runTest {
        val cores = cores()
        val box = outbox(cores)
        core.online()
        core.onSend = { _, _ -> throw PhoneFailure.Refused(null, "no") }
        val id = box.send(a, "one")
        runCurrent()
        box.send(a, "one")
        runCurrent()
        box.again(id)
        runCurrent()
        assertEquals(3, core.names.distinct().size)
    }

    @Test
    fun `a connection that ends in between has the message wait for the next`() = runTest {
        val cores = cores()
        val box = outbox(cores)
        val held = CompletableDeferred<Unit>()
        core.onSend = { _, _ ->
            held.await()
            throw PhoneFailure.Lost()
        }
        core.online()
        box.send(a, "one")
        runCurrent()
        core.away()
        held.complete(Unit)
        runCurrent()
        assertEquals(Outgoing.State.Waiting, box.all.value.single().state)
        core.onSend = { _, _ -> }
        core.online()
        runCurrent()
        assertEquals(Outgoing.State.Arrived, box.all.value.single().state)
        assertEquals(2, sent().size)
    }

    @Test
    fun `a message that is refused says so and stays`() = runTest {
        val cores = cores()
        val box = outbox(cores)
        core.online()
        core.onSend = { _, _ -> throw PhoneFailure.Refused(null, "too large") }
        box.send(a, "one")
        runCurrent()
        assertTrue(box.all.value.single().stuck)
        assertEquals("also after the app was ended", "one", outbox(cores).all.value.single().text)
        assertEquals("one", box.takeBack(box.all.value.single().id))
    }

    @Test
    fun `a message is shown once, whether its row or its answer comes first`() = runTest {
        val cores = cores()
        val box = outbox(cores)
        core.online()
        cores.follow(a)
        core.rows("a", rowsAt(0, 0, person("1", "Go", "another")), state = state())
        val answer = CompletableDeferred<Unit>()
        core.onSend = { _, _ -> answer.await() }
        box.send(a, "Go")
        runCurrent()
        fun shown() = unseen(box.all.value, cores.conversation(a).value).map { it.text }
        assertEquals("the same words from before are another message", listOf("Go"), shown())
        core.rows("a", rowsAt(1, 0, person("2", "Go", core.names.last())))
        assertEquals("the row came before the answer", emptyList<String>(), shown())
        box.saw(cores.conversation(a).value)
        assertTrue(box.all.value.isEmpty())
        answer.complete(Unit)
        runCurrent()

        core.onSend = { _, _ -> }
        box.send(a, "And more")
        runCurrent()
        assertEquals("until the core shows it, it is shown from here", listOf("And more"), shown())
        core.rows("a", state = state(working = true, waiting = listOf(WaitingMessage(core.names.last(), "And more"))))
        assertEquals("it waits for the running turn", emptyList<String>(), shown())
    }

    @Test
    fun `a task starts once and knows its session then`() = runTest {
        val cores = cores()
        val box = outbox(cores)
        val id = box.start("home", "/w/app", "Build it")
        runCurrent()
        core.online()
        runCurrent()
        assertEquals(listOf("start /w/app Build it"), sent())
        assertEquals(SessionRef("home", "new"), box.all.value.single().ref)
        box.done(id)
        assertTrue(box.all.value.isEmpty())
        assertFalse(folder.root.resolve("outbox.json").exists())
    }

    @Test
    fun `a file that is damaged loses what is in it and not the app`() = runTest {
        folder.root.resolve("outbox.json").writeText("[{\"id\":")
        assertTrue(outbox(cores()).all.value.isEmpty())
    }
}
