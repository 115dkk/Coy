package dev.dkk115.coy.ui

import dev.dkk115.coy.core.Cores
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.PhoneFailure
import dev.dkk115.coy.core.Say
import dev.dkk115.coy.core.Setting
import dev.dkk115.coy.core.SettingKind
import dev.dkk115.coy.core.SettingsGroup
import dev.dkk115.coy.core.SettingsPage
import dev.dkk115.coy.core.SettingsRefused
import dev.dkk115.coy.model.SettingChange
import dev.dkk115.coy.ui.settings.ConfigState
import dev.dkk115.coy.ui.settings.Configs
import dev.dkk115.coy.ui.settings.settings
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import dev.dkk115.coy.core.SettingChange as CoreChange
import dev.dkk115.coy.model.Say as ModelSay
import dev.dkk115.coy.model.SettingKind as Kind

/** What becomes of a change of the computer's settings between the finger and the computer. */
@OptIn(ExperimentalCoroutinesApi::class)
class ConfigsTest {
    private val core = FakeCore()
    private var on = false
    private val moves = ArrayList<String>()

    private fun say(text: String) = Say(text, emptyMap(), true)

    private fun page(id: String, vararg settings: Setting) = SettingsPage(id, say(id), listOf(SettingsGroup(null, settings.toList(), null)), false)

    private fun setting(id: String, kind: SettingKind) = Setting(id, say(id), kind, null, true, null)

    private fun switched() = page("auto", setting("enabled", SettingKind.Switch(on)))

    private fun TestScope.configs(): Configs {
        val cores = Cores(backgroundScope) { 0 }
        cores.add("home", "Home", way = core.way)
        runCurrent()
        core.online()
        core.onSettings = { switched() }
        return Configs(backgroundScope, cores)
    }

    private fun Configs.there(page: String = "auto") = state("home", page).value as ConfigState.There

    private fun Configs.switchTo(to: Boolean) = change("home", "auto", "enabled", SettingChange.On(to), moves::add)

    @Test
    fun `a switch that is turned three times ends as it was left`() = runTest {
        val configs = configs()
        configs.read("home", "auto")
        runCurrent()
        val answers = List(3) { CompletableDeferred<Unit>() }
        var at = 0
        core.onSetting = { _, _, change ->
            answers[at++].await()
            on = (change as CoreChange.On).on
            switched()
        }
        listOf(true, false, true).forEach { configs.switchTo(it) }
        runCurrent()
        assertEquals("one after the other", 1, core.asked.count { it == "set auto enabled" })
        assertEquals(mapOf("enabled" to SettingChange.On(true)), configs.there().going)
        answers.forEach {
            it.complete(Unit)
            runCurrent()
        }
        assertTrue(on)
        assertTrue(configs.there().going.isEmpty())
        assertEquals(Kind.Switch(true), configs.there().page.settings.single().kind)
    }

    @Test
    fun `a page that is read while a change is on its way does not bring back what was`() = runTest {
        val configs = configs()
        configs.read("home", "auto")
        runCurrent()
        val answer = CompletableDeferred<Unit>()
        core.onSetting = { _, _, _ ->
            answer.await()
            on = true
            switched()
        }
        configs.switchTo(true)
        configs.read("home", "auto")
        runCurrent()
        assertEquals("the read waits", 1, core.asked.count { it == "settings auto" })
        answer.complete(Unit)
        runCurrent()
        assertEquals(2, core.asked.count { it == "settings auto" })
        assertEquals(Kind.Switch(true), configs.there().page.settings.single().kind)
    }

    @Test
    fun `what the computer refuses is kept with its reason, and the page is read again`() = runTest {
        val configs = configs()
        configs.read("home", "auto")
        runCurrent()
        core.onSetting = { _, _, _ -> throw SettingsRefused.Said(Say("The setting could not be saved.", emptyMap(), false)) }
        configs.switchTo(true)
        runCurrent()
        val refused = configs.there().refused.getValue("enabled")
        assertEquals(SettingChange.On(true) to ModelSay("The setting could not be saved."), refused.change to refused.why)
        assertEquals(2, core.asked.count { it == "settings auto" })
        configs.switchTo(true)
        assertTrue("until it is tried again", configs.there().refused.isEmpty())
    }

    @Test
    fun `without a connection the change is refused and the page stays`() = runTest {
        val configs = configs()
        configs.read("home", "auto")
        runCurrent()
        core.onSetting = { _, _, _ -> throw SettingsRefused.Client(PhoneFailure.Lost()) }
        configs.switchTo(true)
        runCurrent()
        assertEquals(ModelSay("Not connected"), configs.there().refused.getValue("enabled").why)
        assertEquals("nobody is there to be asked", 1, core.asked.count { it == "settings auto" })
    }

    @Test
    fun `a page whose subject was deleted gives way to the one above it`() = runTest {
        val configs = configs()
        val above = { items: List<String> -> page("agents", *items.map { setting(it, SettingKind.Further("agents/$it", null)) }.toTypedArray()) }
        core.onSettings = { id -> if (id == "agents") above(listOf("a", "b")) else page(id, setting("delete", SettingKind.Press(true))) }
        configs.read("home", "agents")
        runCurrent()
        assertEquals(ModelSay("a", own = true), configs.title("home", "agents/a"))
        assertNull(configs.title("home", "agents/c"))
        configs.opens("home", "agents/a")
        configs.read("home", "agents/a")
        runCurrent()
        core.onSetting = { _, _, _ -> above(listOf("b")) }
        configs.change("home", "agents/a", "delete", SettingChange.Pressed, moves::add)
        runCurrent()
        assertEquals(listOf("agents"), moves)
        assertEquals(listOf("b"), configs.there("agents").page.settings.map { it.id })
        assertEquals(ConfigState.Loading, configs.state("home", "agents/a").value)
    }

    @Test
    fun `an old computer and a page that is gone are told apart, and one that is away is only waited for`() = runTest {
        val configs = configs()
        fun comesTo(refused: SettingsRefused): ConfigState {
            core.onSettings = { throw refused }
            configs.opens("home", "auto")
            configs.read("home", "auto")
            runCurrent()
            return configs.state("home", "auto").value
        }
        assertEquals(ConfigState.OldComputer, comesTo(SettingsRefused.OldComputer()))
        assertEquals(ConfigState.Gone, comesTo(SettingsRefused.Gone()))
        assertEquals(ConfigState.Loading, comesTo(SettingsRefused.Client(PhoneFailure.Closed())))
        assertEquals(ConfigState.Refused(null), comesTo(SettingsRefused.Client(PhoneFailure.Protocol("why"))))
    }
}
