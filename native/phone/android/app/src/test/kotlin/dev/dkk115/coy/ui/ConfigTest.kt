package dev.dkk115.coy.ui

import android.os.Looper
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isToggleable
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Confirms
import dev.dkk115.coy.model.Entry
import dev.dkk115.coy.model.ModelChoice
import dev.dkk115.coy.model.ModelGroup
import dev.dkk115.coy.model.ModelName
import dev.dkk115.coy.model.Say
import dev.dkk115.coy.model.Setting
import dev.dkk115.coy.model.SettingChange
import dev.dkk115.coy.model.SettingKind
import dev.dkk115.coy.model.SettingOption
import dev.dkk115.coy.model.SettingsGroup
import dev.dkk115.coy.model.SettingsPage
import dev.dkk115.coy.ui.settings.ConfigActions
import dev.dkk115.coy.ui.settings.ConfigScreen
import dev.dkk115.coy.ui.settings.ConfigState
import dev.dkk115.coy.ui.settings.found
import dev.dkk115.coy.ui.settings.lost
import dev.dkk115.coy.ui.settings.placeOf
import dev.dkk115.coy.ui.settings.stepOf
import dev.dkk115.coy.ui.settings.stepped
import dev.dkk115.coy.ui.settings.timeOf
import dev.dkk115.coy.ui.settings.with
import dev.dkk115.coy.ui.theme.CoyTheme
import dev.dkk115.coy.words.SETTINGS
import dev.dkk115.coy.words.text
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h640dp-xhdpi")
class ConfigTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private var state by mutableStateOf<ConfigState>(ConfigState.Loading)
    private val sent = ArrayList<Pair<String, SettingChange>>()
    private val opened = ArrayList<String>()
    private var backs = 0
    private val why = Say("The disk is full.", own = true)

    private fun own(text: String) = Say(text, own = true)

    private fun setting(kind: SettingKind, asks: Confirms? = null) = Setting("it", own("It"), kind, asks = asks)

    private fun page(vararg items: Setting, draft: Boolean = false) = SettingsPage("page", own("Page"), listOf(SettingsGroup(null, items.toList())), draft)

    private fun shows(vararg items: Setting, draft: Boolean = false) = shows(ConfigState.There(page(*items, draft = draft)))

    private fun shows(first: ConfigState) {
        state = first
        val actions =
            ConfigActions(back = { backs++ }, open = { opened += it }, change = { setting, change ->
                sent += setting to change
                (state as? ConfigState.There)?.let { state = it.sends(setting, change) }
            })
        rule.setContent { CoyTheme { ConfigScreen(state, null, "Office", MODELS, actions) } }
        settle()
    }

    private fun settle() = repeat(3) {
        shadowOf(Looper.getMainLooper()).idle()
        rule.waitForIdle()
    }

    private fun refuses() {
        val (setting, change) = sent.last()
        rule.runOnUiThread { state = (state as ConfigState.There).refuses(setting, change, why) }
        settle()
    }

    private fun tap(text: String) {
        rule.onNodeWithText(text).performClick()
        settle()
    }

    private fun back() {
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        settle()
    }

    private fun there(text: String) = rule.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty()

    @Test
    fun `a switch turns at once, and goes back with the reason when the computer refuses`() {
        shows(setting(SettingKind.Switch(false)))
        rule.onNode(isToggleable()).assertIsOff().performClick()
        settle()
        assertEquals(listOf("it" to SettingChange.On(true)), sent)
        rule.onNode(isToggleable()).assertIsOn()
        refuses()
        rule.onNode(isToggleable()).assertIsOff().assertTextContains(why.text)
        rule.onNode(isToggleable()).performClick()
        settle()
        assertFalse("the person tries it again", there(why.text))
    }

    @Test
    fun `only the option that is asked about asks, and nothing is sent before the answer`() {
        val asks = Confirms(own("Turn it off"), own("Then anything runs."), own("Turn off"), danger = true, to = "off")
        val options = listOf(SettingOption("on", own("Judged")), SettingOption("off", own("Not judged")), SettingOption("half", own("Half")))
        shows(setting(SettingKind.OneOf("on", options), asks))
        tap("It")
        tap("Not judged")
        assertTrue(there("Then anything runs.") && sent.isEmpty())
        tap("Cancel")
        assertTrue(sent.isEmpty() && there("Half"))
        tap("Not judged")
        tap("Turn off")
        assertEquals(SettingChange.Chosen("off"), sent.single().second)
        assertFalse(there("Half"))
        tap("It")
        tap("Half")
        assertEquals("this one goes without a question", SettingChange.Chosen("half"), sent.last().second)
    }

    @Test
    fun `an entry is added, several at once, changed and removed`() {
        val list = SettingKind.Listed(listOf(Entry("npm test"), Entry("git push", "Ask me.")), own("Command"), own("Message"), code = true)
        shows(setting(list))
        tap("Add")
        rule.onNodeWithContentDescription("Command").performTextInput("ls\n  pwd ")
        settle()
        rule.onNodeWithText("Add", useUnmergedTree = false).let { rule.onAllNodesWithText("Add")[1].performClick() }
        settle()
        val added = list.entries + Entry("ls") + Entry("pwd")
        assertEquals(SettingChange.Entries(added), sent.last().second)
        rule.runOnUiThread { state = (state as ConfigState.There).took("it", sent.last().second, page(setting(list.copy(entries = added)))) }
        settle()
        tap("npm test")
        rule.onNodeWithContentDescription("Command").performTextReplacement("npm run test")
        settle()
        tap("Save")
        assertEquals(Entry("npm run test"), (sent.last().second as SettingChange.Entries).entries[0])
        refuses()
        assertTrue(there("npm test") && there(why.text))
        tap("npm test")
        rule.onNodeWithContentDescription("Command").assertTextContains("npm run test")
        tap("Remove")
        assertEquals(added.drop(1), (sent.last().second as SettingChange.Entries).entries)
    }

    @Test
    fun `a long text is left only after a question, and is there again when it was refused`() {
        shows(setting(SettingKind.Written("One.", lines = true, usual = "As shipped.")))
        tap("It")
        rule.onNodeWithText("Save").assertIsNotEnabled()
        back()
        assertFalse("nothing was typed", there("Save"))
        tap("It")
        rule.onNode(hasSetTextAction()).performTextReplacement("Two.")
        back()
        tap("Keep editing")
        rule.onNode(hasSetTextAction()).assertTextContains("Two.")
        tap("Save")
        assertEquals(SettingChange.Text("Two."), sent.single().second)
        assertTrue("the page shows it already", there("Two."))
        refuses()
        assertTrue(there("One.") && there(why.text))
        tap("It")
        rule.onNode(hasSetTextAction()).assertTextContains("Two.")
        rule.onNodeWithText("Save").assertIsEnabled()
        back()
        tap("Discard")
        assertTrue(there("One.") && backs == 0)
        tap("It")
        tap("Reset to defaults")
        tap("Save")
        assertEquals(SettingChange.Text("As shipped."), sent.last().second)
    }

    @Test
    fun `a text of twenty thousand letters is changed and sent whole`() {
        val long = List(400) { "Rule $it: do not touch the folder of the releases." }.joinToString("\n").padEnd(20_000, '.')
        shows(setting(SettingKind.Written(long, lines = true)))
        tap("It")
        rule.onNode(hasSetTextAction()).performTextInput("!")
        tap("Save")
        assertEquals("$long!", (sent.single().second as SettingChange.Text).text)
    }

    @Test
    fun `a form goes as a whole, and is not left with something in it without a question`() {
        val fields =
            arrayOf(
                Setting("name", own("Name"), SettingKind.Written("", lines = false)),
                Setting("url", own("Address"), SettingKind.Written("", lines = false, code = true)),
                Setting("on", own("On"), SettingKind.Switch(true)),
                Setting("add", own("Add server"), SettingKind.Press()),
            )
        shows(*fields, draft = true)
        back()
        assertEquals("nothing is in it", 0, backs)
        rule.onNodeWithContentDescription("Name").performTextInput("docs\n")
        rule.onNodeWithContentDescription("Address").performTextInput("https://a.example")
        rule.onNode(isToggleable()).performScrollTo().performClick()
        settle()
        assertTrue("it stays on the phone", sent.isEmpty())
        back()
        assertTrue(there("Discard"))
        tap("Keep editing")
        rule.onNodeWithText("Add server").performScrollTo().performClick()
        settle()
        val filled = mapOf("name" to "docs ", "url" to "https://a.example", "on" to "off")
        assertEquals(listOf("add" to SettingChange.Filled(filled)), sent)
        rule.onNodeWithText("Add server").performClick()
        assertEquals("it is on its way", 1, sent.size)
        refuses()
        assertTrue(there(why.text))
        rule.onNodeWithContentDescription("Name").assertTextContains("docs ")
        back()
        tap("Discard")
        assertEquals(1, backs)
    }

    @Test
    fun `a number goes by steps and by the keyboard, within its bounds`() {
        shows(setting(SettingKind.Number(9, 1, 10)))
        tap("It")
        rule.onNodeWithContentDescription("Increase").performClick()
        settle()
        rule.onNodeWithContentDescription("Increase").assertIsNotEnabled()
        assertTrue(there("1 to 10"))
        rule.onNode(hasSetTextAction()).performTextReplacement("x40")
        settle()
        rule.onNode(hasSetTextAction()).assertTextContains("40")
        rule.onNodeWithText("Save").assertIsNotEnabled()
        rule.onNode(hasSetTextAction()).performTextReplacement("4")
        rule.onNode(hasSetTextAction()).performImeAction()
        settle()
        assertEquals(SettingChange.Amount(4), sent.single().second)
        assertEquals(listOf(1L, 1L, 10L, 10_000L), listOf(stepOf(1, 10), stepOf(0, 200), stepOf(10, 3_600), stepOf(1_000, 2_000_000)))
        assertEquals(listOf(20L, 0L, 30L, 10L), listOf(stepped(13, 1, 10), stepped(10, -1, 10), stepped(20, 1, 10), stepped(13, -1, 10)))
    }

    @Test
    fun `a time of day is picked on a clock, and nobody types it`() {
        shows(setting(SettingKind.Time("22:00")))
        assertTrue("as the phone writes a time", there("10:00\u00a0PM"))
        tap("It")
        rule.onAllNodes(hasSetTextAction()).assertCountEquals(0)
        rule.onNodeWithText("Save").assertIsNotEnabled()
        rule.onNodeWithContentDescription("7 o'clock").performClick()
        // The dial turns to the minutes a moment later.
        rule.waitUntil { rule.onAllNodesWithContentDescription("30 minutes").fetchSemanticsNodes().isNotEmpty() }
        rule.onNodeWithContentDescription("30 minutes").performClick()
        settle()
        tap("Save")
        assertEquals("as the computer writes it", SettingChange.Text("19:30"), sent.single().second)
        assertTrue(there("7:30\u00a0PM"))
        refuses()
        tap("It")
        rule.onNodeWithText("Save").assertIsEnabled()
        assertEquals(listOf(null, null), listOf("", "25:00").map(::timeOf))
    }

    @Test
    fun `a model is picked with its effort, or none`() {
        shows(setting(SettingKind.AModel(null, own("That of the conversation"))))
        tap("It")
        assertTrue("the program that the account has for a model", there("CVP: Defense Access"))
        tap("Swift")
        assertEquals("this one is not told how much to think", ModelChoice("b", "2"), (sent.last().second as SettingChange.Model).choice)
        tap("It")
        tap("Deep")
        tap("XHigh")
        assertEquals(ModelChoice("a", "1", "xhigh"), (sent.last().second as SettingChange.Model).choice)
        tap("It")
        tap("Deep")
        tap("Default value")
        assertEquals(ModelChoice("a", "1"), (sent.last().second as SettingChange.Model).choice)
        tap("It")
        tap("That of the conversation")
        assertNull((sent.last().second as SettingChange.Model).choice)
        assertEquals(listOf("Deep"), MODELS.found("one deep").flatMap { it.models }.map { it.name })
        assertEquals("two lines above the chosen one", 2, MODELS.placeOf(ModelChoice("b", "2"), before = 1))
    }

    @Test
    fun `a page that comes at once shows no sign of waiting, and one that does not says why`() {
        rule.mainClock.autoAdvance = false
        state = ConfigState.Loading
        rule.setContent { CoyTheme { ConfigScreen(state, "Agents", "Office", null, ConfigActions()) } }
        rule.mainClock.advanceTimeBy(200)
        assertTrue(there("Agents") && !there("Loading"))
        rule.mainClock.advanceTimeBy(400)
        assertTrue(there("Loading"))
        rule.mainClock.autoAdvance = true
        rule.runOnUiThread { state = ConfigState.OldComputer }
        settle()
        assertTrue(there("Update Coy on Office"))
        rule.runOnUiThread { state = ConfigState.There(page(Setting("a", own("Reviewer"), SettingKind.Further("agents/reviewer")))) }
        settle()
        rule.onNode(hasText("Reviewer")).performClick()
    }

    @Test
    fun `what the computer answers leaves alone what was changed meanwhile`() {
        val off = page(setting(SettingKind.Switch(false)))
        val on = page(setting(SettingKind.Switch(true)))
        val first = ConfigState.There(off).sends("it", SettingChange.On(true))
        val second = first.sends("it", SettingChange.On(false))
        assertEquals(ConfigState.There(on), first.took("it", SettingChange.On(true), on))
        assertEquals("the later one is still on its way", second.copy(page = on), second.took("it", SettingChange.On(true), on))
        assertEquals(second, second.refuses("it", SettingChange.On(true), why))
    }

    @Test
    fun `an entry that went meanwhile is added anew, and one that was refused is found again`() {
        val (a, b, c) = listOf("a", "b", "c").map { Entry(it) }
        assertEquals(listOf(a, c), listOf(a, b).with(b, listOf(c)))
        assertEquals(listOf(a, c), listOf(a).with(b, listOf(c)))
        assertEquals(c, lost(listOf(a, b), null, listOf(a, b, c)))
        assertNull("it was another one", lost(listOf(a, b), a, listOf(a, b, c)))
        assertEquals(c, lost(listOf(a, b), a, listOf(c, b)))
    }

    @Test
    fun `the words are the desktop's, and what this app does not know is read in English`() {
        val resources = rule.activity.resources
        val strings = mapOf("{{from}} to {{to}}" to R.string.from_to, "Add" to R.string.add)
        assertEquals("1 to 9", resources.text(Say("{{from}} to {{to}}", mapOf("to" to "9", "from" to "1")), strings))
        assertEquals("Add", resources.text(Say("Add"), strings))
        assertEquals("Turn on Reviewer", resources.text(Say("Turn on {{name}}", mapOf("name" to "Reviewer")), strings))
        assertEquals("a {{name}}", resources.text(Say("a {{name}}", own = true), strings))
    }

    @Test
    fun `while a change is under way nothing on the page moves`() {
        shows(
            Setting("it", own("It"), SettingKind.Switch(true), own("What it does.")),
            Setting("one", own("One"), SettingKind.OneOf("a", listOf(SettingOption("a", own("First"))))),
            Setting("last", own("Last"), SettingKind.Press()),
        )
        val before = listOf("It", "One", "Last").map { rule.onNodeWithText(it, useUnmergedTree = true).getUnclippedBoundsInRoot() }
        rule.runOnUiThread {
            state =
                (state as ConfigState.There).sends("it", SettingChange.On(false)).sends("one", SettingChange.Chosen("a")).sends("last", SettingChange.Pressed)
        }
        rule.mainClock.advanceTimeBy(2_000)
        settle()
        assertEquals(before, listOf("It", "One", "Last").map { rule.onNodeWithText(it, useUnmergedTree = true).getUnclippedBoundsInRoot() })
        rule.onNodeWithText("Last").performClick()
        assertTrue("it is not done twice", sent.isEmpty())
    }

    @Test
    fun `each word of the pages has its names in it, in every language`() {
        for (language in listOf("en-rUS", "ko-rKR", "de-rDE", "ja-rJP", "ru-rRU")) {
            RuntimeEnvironment.setQualifiers(language)
            val resources = RuntimeEnvironment.getApplication().resources
            for (key in SETTINGS.keys) {
                val names = Regex("\\{\\{(\\w+)\\}\\}").findAll(key).map { it.groupValues[1] }.toSet()
                // A count is a number, everything else is a name.
                val given = names.associateWith { if (it == "count") "7" else "<$it>" }
                val said = resources.text(Say(key, given))
                assertTrue("$language: $said", given.values.all { it in said } && "%" + "1" !in said && "{{" !in said)
            }
        }
    }

    private companion object {
        val MODELS =
            listOf(
                ModelGroup("a", "One", listOf(ModelName("1", "Deep", listOf("high", "xhigh"), "CVP: Defense Access"))),
                ModelGroup("b", "Two", listOf(ModelName("2", "Swift"))),
            )
    }
}
