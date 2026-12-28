package dev.dkk115.coy.core

import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import dev.dkk115.coy.model.FolderAnswer as Answer
import dev.dkk115.coy.model.Here as Place
import dev.dkk115.coy.model.HookFailure as Failure
import dev.dkk115.coy.model.HookMoment as Moment
import dev.dkk115.coy.model.HookOwner as Owner
import dev.dkk115.coy.model.HookQuiet as Quiet
import dev.dkk115.coy.model.HookRule as Rule
import dev.dkk115.coy.model.HookRuns as Runs
import dev.dkk115.coy.model.HookTarget as Target
import dev.dkk115.coy.model.HookView as View

@OptIn(ExperimentalCoroutinesApi::class)
class HooksTest {
    private val switch = HookSwitch(true, false, null)
    private val row = HookRow("key", HookMoment.UNKNOWN, "Another", "read", HookRuns.Program("node guard.js", "guard.js"), switch, null, null, false, false)
    private val card = HookCard("/work", listOf(row), true, "why")
    private val page = HookPage(switch, emptyList(), null, listOf(HookProblem("file", "bad")))

    private fun shown(row: HookRow) = (HookView.Card(card.copy(rows = listOf(row))).toModel() as View.Card).card!!.rows.single()

    @Test
    fun `every moment, quiet reason and kind of rule keeps its meaning`() {
        assertEquals(Moment.entries, HookMoment.entries.map { shown(row.copy(moment = it)).moment })
        assertEquals(Quiet.entries, HookQuiet.entries.map { shown(row.copy(quiet = it)).quiet })
        assertEquals(Rule.entries.map { Runs.Rule(it) }, HookRule.entries.map { shown(row.copy(runs = HookRuns.Rule(it))).runs })
        assertEquals("Another", shown(row).event)
        assertEquals(Runs.Program("node guard.js", "guard.js"), shown(row).runs)
        assertEquals(Runs.Tool("server:tool"), shown(row.copy(runs = HookRuns.Tool("server:tool"))).runs)
        assertEquals(Runs.Address("url"), shown(row.copy(runs = HookRuns.Address("url"))).runs)
        assertEquals(Runs.Question("why"), shown(row.copy(runs = HookRuns.Question("why"))).runs)
        assertNull(shown(row).quiet)
        assertNull(shown(row).agents)
        assertEquals(emptyList<String>(), shown(row.copy(agents = emptyList())).agents)
        val some = shown(row.copy(agents = listOf("one"), byModel = true, isNew = true))
        assertEquals(listOf("one"), some.agents)
        assertTrue(some.byModel && some.isNew)
    }

    @Test
    fun `owners, answers and switches keep the order, path and refusal`() {
        val owners = listOf(HookOwner.Own, HookOwner.Env, HookOwner.Plugin("id", "name"), HookOwner.Project("/work"))
        val groups = owners.map { HookGroup(it, listOf(row)) }
        assertEquals(FolderAnswer.entries, Answer.entries.map { it.toCore() })
        FolderAnswer.entries.forEachIndexed { index, answer ->
            val folder = HookFolder("/work", answer, false, "no")
            val view = HookView.Page(page.copy(groups = groups, folder = folder, all = HookSwitch(false, true, "wait"))).toModel() as View.Page
            assertEquals(listOf(Owner.Own, Owner.Env, Owner.Plugin("id", "name"), Owner.Project("/work")), view.page.groups.map { it.owner })
            assertEquals(Answer.entries[index], view.page.folder?.answer)
            assertEquals("no", view.page.folder?.refused)
            assertEquals("/work", view.page.folder?.path)
            assertEquals("key", view.page.groups.last().rows.single().name)
            assertFalse(view.page.all.on)
            assertTrue(view.page.all.isChanging)
            assertEquals("wait", view.page.all.refused)
            assertEquals("file", view.page.problems.single().file)
            assertEquals("bad", view.page.problems.single().text)
        }
    }

    @Test
    fun `only the last viewer closes a watch and a new connection restores it`() = runTest {
        val core = FakeCore()
        val cores = Cores(backgroundScope)
        cores.add("home", "Home", way = core.way)
        val target = Target.Page("/work")
        val field = Target.Card(Place.InSession("a"))
        val settings = cores.watchHooks("home", target)
        assertSame(settings, cores.watchHooks("home", target))
        val question = cores.watchHooks("home", field)
        assertEquals(View.Reading, settings.value)
        runCurrent()
        core.online()
        assertEquals(2, core.asked.size)
        core.tell(PhoneUpdate.Hooks(HookTarget.Page("/work"), HookView.Page(page)))
        assertEquals(HookView.Page(page).toModel(), settings.value)
        assertEquals(View.Reading, question.value)
        val at = HookTarget.Card(Here.Session("a"))
        core.tell(PhoneUpdate.Hooks(at, HookView.Card(card)))
        val value = (question.value as View.Card).card!!
        assertEquals("/work", value.path)
        assertTrue(value.isChanging)
        assertEquals("why", value.refused)
        core.tell(PhoneUpdate.Hooks(at, HookView.Card(null)))
        assertEquals(View.Card(null), question.value)
        cores.unwatchHooks("home", target)
        assertEquals(2, core.asked.size)
        cores.unwatchHooks("home", target)
        assertTrue(core.asked.last().startsWith("unwatch hooks"))
        cores.add("home", "Home", anew = true, way = core.way)
        runCurrent()
        assertEquals(3, core.asked.count { it.startsWith("watch hooks") })
        core.online()
        core.tell(PhoneUpdate.Hooks(at, HookView.Failed(HookFailure.OldComputer)))
        assertFalse(cores.computers.value.single().hooks)
        core.away()
        core.online()
        assertFalse(cores.computers.value.single().hooks)
        core.tell(PhoneUpdate.Link(LinkState.Online(FakeCore.INFO.copy(version = "1.1.0"))))
        assertTrue(cores.computers.value.single().hooks)
        cores.unwatchHooks("home", field)
        assertEquals(HookTarget.Page(null), Target.Page().toCore())
        assertEquals(HookTarget.Card(Here.Folder("/work")), Target.Card(Place.NewTask("/work")).toCore())
        assertEquals(View.Card(null), cores.watchHooks("home", Target.Card(Place.NewTask(null))).value)
    }

    @Test
    fun `each change reports whether it was taken and failures stay typed`() = runTest {
        val core = FakeCore()
        val cores = Cores(backgroundScope)
        cores.add("home", "Home", way = core.way)
        runCurrent()
        core.online()
        assertEquals(listOf(Folder("/w/app", "app")), cores.folders("home"))
        assertNull(cores.setHook("home", "mine", false))
        assertNull(cores.setAllHooks("home", true))
        assertNull(cores.answerHookFolder("home", "/work", Answer.None))
        assertNull(cores.markHooksSeen("home", "/work"))
        assertEquals(listOf("switch mine false", "all true", "answer /work NONE", "seen /work"), core.asked)
        val failures =
            listOf(
                HookFailure.OldComputer to Failure.OldComputer,
                HookFailure.Busy to Failure.Busy,
                HookFailure.Refused("wait") to Failure.Refused("wait"),
                HookFailure.Away to Failure.Away,
                HookFailure.Unknown to Failure.Unknown,
                HookFailure.Failed to Failure.Failed,
            )
        for ((why, expected) in failures) {
            core.onHookChange = { why }
            assertEquals(expected, cores.setHook("home", "mine", true))
            assertEquals(View.Failed(expected), HookView.Failed(why).toModel())
        }
        assertEquals(Failure.Away, cores.setAllHooks("gone", false))
    }
}
