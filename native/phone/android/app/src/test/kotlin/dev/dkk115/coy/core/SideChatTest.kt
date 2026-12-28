package dev.dkk115.coy.core

import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.SideChat
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import dev.dkk115.coy.model.ModelChoice as Choice
import dev.dkk115.coy.model.SideState as State
import dev.dkk115.coy.model.SideWhy as Why

@OptIn(ExperimentalCoroutinesApi::class)
class SideChatTest {
    private val a = SessionRef("home", "a")
    private val choice = ModelChoice("p", "m", null)
    private val who = SideAnswerer(choice, "Moon")
    private val info = SideInfo(null, true, true, null, who, null, "52.3k", true)

    private fun exchange(state: SideState, trouble: SideTrouble? = null) = SideExchange("id", "why?", 123L, "so", state, trouble, "Moon")

    @Test
    fun `all states and reasons keep their meaning`() {
        val states = listOf(State.Running, State.Done, State.Stopped, State.Failed)
        assertEquals(states.size, SideState.entries.size)
        SideState.entries.forEachIndexed { index, state ->
            val edit = SideEdit.Splice(0u, 0u, listOf(exchange(state)))
            val chat = PhoneUpdate.SideChat("a", true, listOf(edit), info).applyTo(SideChat())
            assertEquals(states[index], chat.exchanges.single().state)
            assertEquals(state == SideState.RUNNING, chat.isAnswering)
        }
        val reasons = listOf(Why.NoConversation, Why.NoModel, Why.Busy, Why.TooLong, Why.OtherVersion, Why.Unreachable, Why.CutOff, Why.NoWords, Why.Other)
        assertEquals(reasons.size, SideWhy.entries.size)
        SideWhy.entries.forEachIndexed { index, why ->
            val failure = SideTrouble(why, "detail")
            val edit = SideEdit.Splice(0u, 0u, listOf(exchange(SideState.FAILED, failure)))
            val chat = PhoneUpdate.SideChat("a", true, listOf(edit), info.copy(trouble = failure)).applyTo(SideChat())
            assertEquals(reasons[index], chat.trouble?.why)
            assertEquals("detail", chat.trouble?.detail)
            assertEquals(chat.trouble, chat.exchanges.single().trouble)
        }
    }

    @Test
    fun `one watch per conversation and edits never touch the main rows`() = runTest {
        val core = FakeCore()
        val cores = Cores(backgroundScope)
        cores.add("home", "Home", way = core.way)
        cores.watchSideChat(a)
        cores.watchSideChat(a)
        runCurrent()
        core.online()
        core.rows("a", state = FakeCore.state())
        val main = cores.conversation(a).value
        val side = cores.sideChat(a)
        assertEquals(listOf("open a", "watch a"), core.asked)
        core.tell(PhoneUpdate.SideChat("a", true, emptyList(), info.copy(sending = "why?")))
        assertEquals("why?", side.value.sending)
        assertTrue(side.value.isAnswering)
        val add = SideEdit.Splice(0u, 0u, listOf(exchange(SideState.RUNNING)))
        core.tell(PhoneUpdate.SideChat("a", false, listOf(add), info))
        assertNull(side.value.chosen)
        assertEquals("Moon", side.value.answers?.name)
        assertEquals("52.3k", side.value.tokens)
        assertTrue(side.value.cached)
        val done = SideEdit.Replace(0u, exchange(SideState.DONE).copy(answer = "more"))
        core.tell(PhoneUpdate.SideChat("a", false, listOf(done), info.copy(chosen = who)))
        assertEquals(Choice("p", "m"), side.value.chosen?.choice)
        assertEquals("more", side.value.exchanges.single().answer)
        assertEquals(123L, side.value.exchanges.single().askedAt)
        assertSame(main, cores.conversation(a).value)
        cores.unwatchSideChat(a)
        assertFalse(core.asked.contains("unwatch a"))
        cores.unwatchSideChat(a)
        assertEquals("unwatch a", core.asked.last())
        cores.watchSideChat(a)
        assertEquals("watch a", core.asked.last())
        core.tell(PhoneUpdate.SideChat("a", true, emptyList(), info.copy(isRead = false, supported = false)))
        assertTrue(side.value.exchanges.isEmpty())
        assertFalse(side.value.supported)
        assertFalse(side.value.isRead)
        fun has() = cores.computers.value.single().sideChat
        assertFalse("the computer has none, for no conversation", has())
        core.away()
        core.online()
        assertFalse("it is the same Coy", has())
        core.tell(PhoneUpdate.Link(LinkState.Online(FakeCore.INFO.copy(version = "1.1.0"))))
        assertTrue("another one may have them", has())
        cores.readSideChatAgain(a)
        assertEquals("watch a", core.asked.last())
        cores.unwatchSideChat(a)
        val asked = core.asked.size
        cores.readSideChatAgain(a)
        assertEquals("nobody looks", asked, core.asked.size)
    }

    @Test
    fun `a late refusal still returns the question exactly once and the picker can leave the choice to Coy`() = runTest {
        val core = FakeCore()
        val cores = Cores(backgroundScope)
        val back = mutableListOf<Pair<SessionRef, String>>()
        cores.onSideRefused = { ref, question -> back.add(ref to question) }
        cores.add("home", "Home", way = core.way)
        runCurrent()
        core.online()
        cores.watchSideChat(a)
        runCurrent()
        cores.askBeside(a, "why?")
        assertEquals("beside a why?", core.asked.last())
        cores.follow(a)
        cores.unwatchSideChat(a)
        assertEquals("it is shown at once", "why?", cores.sideChat(a).value.sending)
        cores.askBeside(a, "from the field for the agent")
        assertEquals("the chat need not be open for it", "beside a from the field for the agent", core.asked.last())
        core.tell(PhoneUpdate.SideChat("a", true, emptyList(), info.copy(sending = "why?")))
        core.tell(PhoneUpdate.SideRefused("a", "why?", SideTrouble(SideWhy.UNREACHABLE, null)))
        assertNull("the library may say nothing else of it", cores.sideChat(a).value.sending)
        cores.watchSideChat(a)
        core.tell(PhoneUpdate.SideChat("a", true, emptyList(), info))
        assertEquals(listOf(a to "why?"), back)
        assertEquals(Why.Unreachable, cores.sideChat(a).value.refused?.trouble?.why)
        cores.askBeside(a, "again")
        assertNull(cores.sideChat(a).value.refused)
        core.onSideStop = { SideTrouble(SideWhy.BUSY, null) }
        assertEquals(Why.Busy, cores.stopSideChat(a)?.why)
        assertNull(cores.clearSideChat(a))
        val choices = mutableListOf<ModelChoice?>()
        core.onSideModel = {
            choices.add(it)
            null
        }
        cores.chooseSideModel("home", Choice("p", "m"))
        cores.chooseSideModel("home", null)
        assertEquals(listOf(choice, null), choices)
    }
}
