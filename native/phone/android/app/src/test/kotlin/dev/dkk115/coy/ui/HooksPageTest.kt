package dev.dkk115.coy.ui

import android.os.Looper
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertWidthIsAtLeast
import androidx.compose.ui.test.click
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isToggleable
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.height
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.ExperimentalRoborazziApi
import com.github.takahirom.roborazzi.captureScreenRoboImage
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.add
import dev.dkk115.coy.core.FakeCore.Companion.reply
import dev.dkk115.coy.core.FakeCore.Companion.request
import dev.dkk115.coy.core.FakeCore.Companion.rowsAt
import dev.dkk115.coy.core.FakeCore.Companion.session
import dev.dkk115.coy.core.FakeCore.Companion.state
import dev.dkk115.coy.core.FolderAnswer
import dev.dkk115.coy.core.Here
import dev.dkk115.coy.core.HookCard
import dev.dkk115.coy.core.HookFailure
import dev.dkk115.coy.core.HookFolder
import dev.dkk115.coy.core.HookGroup
import dev.dkk115.coy.core.HookMoment
import dev.dkk115.coy.core.HookOwner
import dev.dkk115.coy.core.HookPage
import dev.dkk115.coy.core.HookProblem
import dev.dkk115.coy.core.HookQuiet
import dev.dkk115.coy.core.HookRow
import dev.dkk115.coy.core.HookRuns
import dev.dkk115.coy.core.HookSwitch
import dev.dkk115.coy.core.HookTarget
import dev.dkk115.coy.core.HookView
import dev.dkk115.coy.core.PhoneUpdate
import dev.dkk115.coy.core.Say
import dev.dkk115.coy.core.Setting
import dev.dkk115.coy.core.SettingKind
import dev.dkk115.coy.core.SettingsGroup
import dev.dkk115.coy.core.SettingsPage
import dev.dkk115.coy.model.SessionRef
import kotlinx.coroutines.CompletableDeferred
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowSystemClock
import java.io.File
import java.time.Duration

/** The hooks of a computer as a person sees and switches them, over a core that a test plays: it tells what it has as the library does. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h640dp-xhdpi")
class HooksPageTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private val core = FakeCore()
    private val app get() = ApplicationProvider.getApplicationContext<CoyApp>()

    // What the computer has.
    private var all = true
    private val off = HashSet<String>()
    private var answer = FolderAnswer.NONE
    private val new = HashSet<String>()
    private var many = 0
    private var problems = emptyList<HookProblem>()

    /** Those that are on their way, and what was refused, by the name of the hook, `all` or `folder`. */
    private val changing = HashSet<String>()
    private val refused = HashMap<String, String>()
    private val watched = LinkedHashSet<HookTarget>()

    private fun switch(name: String, on: Boolean) = HookSwitch(on, name in changing, refused[name])

    private fun row(name: String, moment: HookMoment, line: String, matcher: String?, quiet: HookQuiet? = null, agents: List<String>? = null): HookRow {
        val on = name !in off
        val why =
            if (!on) {
                null
            } else if (!all) {
                HookQuiet.ALL_OFF
            } else {
                quiet
            }
        return HookRow(
            name,
            moment,
            "Event$name",
            matcher,
            HookRuns.Program(line, line.substringAfterLast('/')),
            switch(name, on),
            why,
            agents,
            false,
            name in new,
        )
    }

    private fun ofProject(): List<HookRow> {
        val why =
            when (answer) {
                FolderAnswer.NONE -> HookQuiet.UNANSWERED
                FolderAnswer.NO -> HookQuiet.REFUSED
                FolderAnswer.YES -> null
            }
        return listOf(
            row("audit", HookMoment.BEFORE_TOOL, "./scripts/audit.sh", "shell", why),
            row("save", HookMoment.TURN_ENDS, "./scripts/save.sh", null, why),
            row("begin", HookMoment.CONVERSATION_OPENS, "./scripts/begin.sh", null, why),
        )
    }

    private fun page(project: String?): HookPage {
        val own =
            listOf(row("guard", HookMoment.BEFORE_TOOL, "node /hooks/guard.mjs", "shell")) +
                List(many) { row("m$it", HookMoment.TURN_ENDS, "/h/more-$it", null) }
        val plugin =
            listOf(
                row("other", HookMoment.BEFORE_TOOL, "/p/guard.exe", null, HookQuiet.OTHER_SYSTEM, listOf("worker")),
                row("tidy", HookMoment.AFTER_TOOL, "/p/tidy.py", "write", null, listOf("worker")),
            )
        val groups =
            listOfNotNull(
                HookGroup(HookOwner.Own, own),
                HookGroup(HookOwner.Plugin("git", "Git Guard"), plugin),
                project?.takeIf { it == FOLDER }?.let { HookGroup(HookOwner.Project(it), ofProject()) },
            )
        val folder = project?.takeIf { it == FOLDER }?.let { HookFolder(it, answer, "folder" in changing, refused["folder"]) }
        return HookPage(switch("all", all), groups, folder, problems)
    }

    private fun view(target: HookTarget): HookView = when (target) {
        is HookTarget.Page -> {
            HookView.Page(page(target.project))
        }

        is HookTarget.Card -> {
            HookView.Card(HookCard(FOLDER, ofProject(), "folder" in changing, refused["folder"]).takeIf { answer == FolderAnswer.NONE && all })
        }
    }

    /** Tells everybody who looks what holds now. */
    private fun tell() = watched.toList().forEach { core.tell(PhoneUpdate.Hooks(it, view(it))) }

    private fun tells() {
        rule.runOnUiThread { tell() }
        settle()
    }

    @Before
    fun connect() {
        core.onHookWatch = {
            watched += it
            core.tell(PhoneUpdate.Hooks(it, view(it)))
        }
        core.onHookChange = { change ->
            val (what, name, value) = change.split(' ') + listOf("", "")
            when (what) {
                "switch" -> if (value == "true") off -= name else off += name
                "all" -> all = name == "true"
                "answer" -> answer = FolderAnswer.valueOf(value)
                "seen" -> new.clear()
            }
            tell()
            null
        }
        core.onSettings = { id ->
            val items =
                when (id) {
                    "" -> listOf("general", "plugins", "storage").map { Setting(it, own(it), SettingKind.Further(it, null), null, true, null) }
                    "agents" -> listOf(Setting("agents/worker", own("Worker"), SettingKind.Further("agents/worker", null), null, true, null))
                    else -> emptyList()
                }
            SettingsPage(id, own("Settings"), listOf(SettingsGroup(null, items, null)), false)
        }
        rule.runOnUiThread { app.cores.add("pc", "Office", way = core.way) }
        rule.waitForIdle()
        core.online()
        core.sessions(add(0, session("a", "Release", folder = FOLDER)))
        settle()
    }

    private fun own(text: String) = Say(text, emptyMap(), true)

    private fun settle() = repeat(3) {
        shadowOf(Looper.getMainLooper()).idle()
        rule.waitForIdle()
        rule.mainClock.advanceTimeBy(300)
    }

    private fun shows(text: String) = rule.onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty()

    private fun offers(says: String) = rule.onAllNodesWithContentDescription(says).fetchSemanticsNodes().isNotEmpty()

    private fun press(text: String) {
        rule.onAllNodesWithText(text, substring = true).onLast().performClick()
        settle()
    }

    private fun go(place: Place) {
        rule.runOnUiThread { app.going.value = place }
        settle()
    }

    private fun back() {
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        settle()
    }

    private fun to(matcher: SemanticsMatcher) {
        rule.onNode(hasScrollToIndexAction()).performScrollToNode(matcher)
        settle()
    }

    private fun toText(text: String) = to(hasText(text, substring = true))

    /** The switch of the hook that a screen reader calls so. */
    private fun switchOf(heard: String) = rule.onNodeWithContentDescription(heard)

    private fun toggle(heard: String) {
        switchOf(heard).performClick()
        settle()
    }

    private val changes get() = core.asked.filter { it.substringBefore(' ') in setOf("switch", "all", "answer", "seen") }

    private fun choose(project: String) {
        toText("Select project")
        press("Select project")
        press(project)
    }

    @Test
    fun `the settings lead to the hooks and say how they stand`() {
        off += "tidy"
        go(Place.Config("pc", ""))
        assertTrue("one of three is off", shows("3 hooks, 1 off"))
        val names =
            rule.onAllNodesWithText("", substring = true).fetchSemanticsNodes().flatMap {
                it.config[SemanticsProperties.Text].map { text ->
                    text.text
                }
            }
        assertEquals(
            "behind the plugins, which bring most of them",
            listOf("plugins", "Hooks", "storage"),
            names.filter {
                it in
                    setOf("plugins", "Hooks", "storage")
            },
        )
        all = false
        tells()
        assertTrue(shows("Off") && !shows("3 hooks"))
        press("Hooks")
        assertTrue(offers(GUARD) && shows("No hook runs."))
        back()
        assertTrue("it lies over the settings", shows("storage"))
    }

    @Test
    fun `each group has its name, and each hook its moment, its program and what is unusual`() {
        problems = listOf(HookProblem("/home/me/hooks.json", "not valid JSON"))
        go(Place.Hooks("pc"))
        assertTrue(shows("Your hooks") && shows("Before a tool runs") && shows("guard.mjs"))
        assertFalse("the whole line is where the hook is opened", shows("node /hooks/guard.mjs"))
        rule.onNodeWithContentDescription(GUARD).assertIsOn().assertIsEnabled().assertHeightIsAtLeast(48.dp).assertWidthIsAtLeast(48.dp)
        toText("Git Guard")
        assertTrue("the agent has its name", shows("Runs only for Worker"))
        assertTrue(shows("Not for the operating system of this computer"))
        switchOf("Before a tool runs, guard.exe").assertIsOn()
        toText("not valid JSON")
        assertTrue(shows("Problems in hooks files") && shows("/home/me/hooks.json"))
        // Opened, a hook tells all of it.
        toText("guard.exe")
        press("guard.exe")
        for (said in listOf("/p/guard.exe", "Eventother", "Runs only for Worker")) assertTrue(said, shows(said))
        assertTrue(offers("Copy") && changes.isEmpty())
    }

    @Test
    fun `a group is folded, says then how many it has, and stays so`() {
        go(Place.Hooks("pc"))
        val head = SemanticsMatcher.keyIsDefined(SemanticsActions.Collapse) and hasText("Git Guard", substring = true)
        to(head)
        rule.onNode(head).performSemanticsAction(SemanticsActions.Collapse)
        settle()
        assertTrue(shows("2 hooks") && !shows("tidy.py"))
        rule.activityRule.scenario.recreate()
        settle()
        toText("Git Guard")
        assertTrue(shows("2 hooks") && !shows("tidy.py"))
        press("Git Guard")
        assertTrue(shows("tidy.py"))
    }

    @Test
    fun `a switch holds while its change is on its way, and takes no second one`() {
        go(Place.Hooks("pc"))
        val answered = CompletableDeferred<HookFailure?>()
        core.onHookChange = {
            off += "guard"
            changing += "guard"
            tell()
            answered.await()
        }
        toggle(GUARD)
        assertEquals(listOf("switch guard false"), changes)
        switchOf(GUARD).assertIsOff()
        toggle(GUARD)
        assertEquals("the first is on its way", 1, changes.size)
        changing.clear()
        answered.complete(null)
        tells()
        switchOf(GUARD).assertIsOff().assertIsEnabled()
        assertFalse(shows("could not be saved"))
    }

    @Test
    fun `a refused change goes back and says why, until the person tries again`() {
        go(Place.Hooks("pc"))
        val why = "The setting could not be saved. The disk is full."
        core.onHookChange = {
            refused["guard"] = "The disk is full."
            tell()
            HookFailure.Refused("The disk is full.")
        }
        toggle(GUARD)
        switchOf(GUARD).assertIsOn()
        assertTrue(shows(why))
        // One that never got there is told here alone.
        refused.clear()
        core.onHookChange = { HookFailure.Away }
        toggle(GUARD)
        assertTrue(shows("Not connected") && !shows(why))
        core.onHookChange = { null }
        toggle(GUARD)
        assertFalse(shows("Not connected"))
    }

    @Test
    fun `with all of them off the others keep their place and cannot be switched`() {
        off += "tidy"
        go(Place.Hooks("pc"))
        rule.onNode(isToggleable() and hasText("Run hooks")).performClick()
        settle()
        assertEquals(listOf("all false"), changes)
        assertTrue(shows("No hook runs."))
        switchOf(GUARD).assertIsOn().assertIsNotEnabled()
        toggle(GUARD)
        assertEquals(1, changes.size)
        to(hasContentDescription(TIDY))
        switchOf(TIDY).assertIsOff().assertIsNotEnabled()
        toText("Run hooks")
        rule.onNode(isToggleable() and hasText("Run hooks")).performClick()
        settle()
        switchOf(GUARD).assertIsOn().assertIsEnabled()
    }

    @Test
    fun `a project is chosen, answered for, and asked about again`() {
        go(Place.Hooks("pc"))
        choose("app")
        assertTrue("which has none", core.asked.last { it.startsWith("watch hooks") }.contains("/w/app"))
        toText("No hooks in this project")
        press("app")
        press("No project")
        toText("Select project")
        assertFalse(shows("No hooks in this project"))
        // The conversation that the person comes from has another one.
        go(Place.Talk(SessionRef("pc", "a")))
        go(Place.Hooks("pc"))
        toText("Not answered")
        assertTrue(shows("work"))
        to(hasText("Run") and SELECTABLE)
        rule.onNode(hasText("Run") and SELECTABLE).assertIsNotSelected().performClick()
        settle()
        assertEquals(listOf("answer $FOLDER YES"), changes)
        rule.onNode(hasText("Run") and SELECTABLE).assertIsSelected().performClick()
        settle()
        assertEquals("it holds already", 1, changes.size)
        toText("Do not run")
        press("Do not run")
        toText("Ask again")
        press("Ask again")
        assertEquals(listOf("YES", "NO", "NONE").map { "answer $FOLDER $it" }, changes)
        assertTrue(shows("Not answered"))
    }

    @Test
    fun `while another project is read the hooks of the person stay`() {
        go(Place.Hooks("pc"))
        core.onHookWatch = { watched += it }
        choose("app")
        rule.mainClock.advanceTimeBy(1_000)
        toText("Loading")
        toText("guard.mjs")
        rule.runOnUiThread { core.tell(PhoneUpdate.Hooks(watched.last(), HookView.Failed(HookFailure.Refused("no such folder")))) }
        settle()
        toText("no such folder")
        assertTrue(shows("Couldn't load the hooks.") && shows("Try again"))
    }

    @Test
    fun `new hooks are seen once all were on the screen and the page is left`() {
        answer = FolderAnswer.YES
        new += setOf("audit", "begin")
        many = 30
        go(Place.Talk(SessionRef("pc", "a")))
        go(Place.Hooks("pc"))
        back()
        assertEquals("nobody has scrolled to them", emptyList<String>(), changes)
        go(Place.Hooks("pc"))
        toText("begin.sh")
        assertTrue(shows("New hook"))
        assertEquals("the page is still there", emptyList<String>(), changes)
        back()
        assertEquals(listOf("seen $FOLDER"), changes)
        go(Place.Hooks("pc"))
        toText("begin.sh")
        assertFalse(shows("New hook"))
    }

    @Test
    fun `an older computer has no way there, and a page kept from before says why`() {
        core.onHookWatch = { core.tell(PhoneUpdate.Hooks(it, HookView.Failed(HookFailure.OldComputer))) }
        go(Place.Config("pc", ""))
        assertTrue(shows("plugins") && !shows("Hooks"))
        val asked = core.asked.count { it.startsWith("watch hooks") }
        go(Place.Hooks("pc"))
        assertTrue(shows("Update Coy on Office") && shows("cannot show its hooks on the phone"))
        go(Place.Talk(SessionRef("pc", "a")))
        assertFalse(shows(ASKS))
        assertEquals("it is not asked again", asked, core.asked.count { it.startsWith("watch hooks") })
    }

    @Test
    fun `away, the hooks can be read and not switched, and are read again afterwards`() {
        go(Place.Hooks("pc"))
        rule.runOnUiThread { core.away() }
        settle()
        switchOf(GUARD).assertIsEnabled()
        assertFalse("a moment without a network moves nothing", shows("connect to Office"))
        rule.runOnUiThread { core.away(attempt = 3) }
        settle()
        toText("connect to Office")
        toText("guard.mjs")
        switchOf(GUARD).assertIsOn().assertIsNotEnabled()
        rule.runOnUiThread { core.online() }
        settle()
        switchOf(GUARD).assertIsEnabled()
        assertFalse(shows("connect to Office"))
        rule.runOnUiThread { app.cores.remove("pc") }
        settle()
        assertFalse("without the computer there is no page", shows("Your hooks"))
    }

    @Test
    fun `a page that is opened as the connection goes is read once the computer is back`() {
        core.onHookWatch = {
            watched += it
            core.tell(PhoneUpdate.Hooks(it, HookView.Failed(HookFailure.Away)))
        }
        go(Place.Hooks("pc"))
        rule.runOnUiThread { core.away() }
        settle()
        assertFalse("nothing went wrong with the hooks", shows("Couldn't load the hooks."))
        rule.runOnUiThread { core.online() }
        tells()
        assertTrue(offers(GUARD))
    }

    @Test
    fun `the hooks are watched only while somebody sees them`() {
        go(Place.Hooks("pc"))
        val watches = { core.asked.filter { "watch hooks Page" in it }.map { it.substringBefore(' ') } }
        val before = watches().size
        rule.activityRule.scenario.moveToState(Lifecycle.State.CREATED)
        settle()
        assertEquals("unwatch", watches().last())
        rule.activityRule.scenario.moveToState(Lifecycle.State.RESUMED)
        settle()
        assertEquals("watch", watches().last())
        assertEquals(before + 2, watches().size)
        assertTrue(offers(GUARD))
        back()
        assertEquals("unwatch", watches().last())
    }

    // The question over a field.

    private fun talk() {
        go(Place.Talk(SessionRef("pc", "a")))
        core.rows("a", rowsAt(0, 0, reply("1", "Hello there")), state = state())
        settle()
    }

    /** The card takes a touch only once it has lain still. */
    private fun pause() {
        ShadowSystemClock.advanceBy(Duration.ofMillis(500))
        settle()
    }

    private val field get() = rule.onAllNodes(hasSetTextAction()).onFirst()

    @Test
    fun `a conversation asks about the hooks of its folder, and all of them are read before the answer`() {
        talk()
        assertEquals("watch hooks ${HookTarget.Card(Here.Session("a"))}", core.asked.last { it.startsWith("watch hooks Card") })
        assertTrue(shows(ASKS) && shows("This folder has 3 hooks. Hooks are programs that run on the computer"))
        assertTrue("the first two", shows("audit.sh") && shows("save.sh") && !shows("begin.sh"))
        assertFalse(shows("./scripts/audit.sh"))
        pause()
        press("Show 1 more")
        for (line in listOf("./scripts/audit.sh", "./scripts/save.sh", "./scripts/begin.sh")) assertTrue(line, shows(line))
        press("Do not run")
        assertEquals(listOf("answer $FOLDER NO"), changes)
        assertFalse("the card and its sheet go", shows(ASKS) || shows("begin.sh"))
    }

    @Test
    fun `the card has just come and takes no touch, and is answered once`() {
        talk()
        rule.onNode(hasText("Run") and BUTTON).performTouchInput { click() }
        settle()
        assertEquals("the finger was on its way to something else", emptyList<String>(), changes)
        pause()
        val answered = CompletableDeferred<HookFailure?>()
        core.onHookChange = {
            changing += "folder"
            tell()
            answered.await()
        }
        rule.onNode(hasText("Run") and BUTTON).performTouchInput { click() }
        settle()
        rule.onNode(hasText("Run") and BUTTON).assertIsNotEnabled()
        assertEquals(listOf("answer $FOLDER YES"), changes)
        changing.clear()
        refused["folder"] = "The disk is full."
        answered.complete(HookFailure.Refused("The disk is full."))
        tells()
        assertTrue(shows("The setting could not be saved. The disk is full."))
        rule.onNode(hasText("Run") and BUTTON).assertIsEnabled()
    }

    @Test
    fun `a request of the agent comes before the card, which is there again after it`() {
        talk()
        assertTrue(shows(ASKS))
        rule.runOnUiThread { core.tell(PhoneUpdate.Requests(listOf(request("r", "a")))) }
        settle()
        assertTrue(shows("Allow") && !shows(ASKS))
        rule.runOnUiThread { core.tell(PhoneUpdate.Requests(emptyList())) }
        settle()
        assertTrue(shows(ASKS) && !shows("Allow"))
    }

    @Test
    fun `answered at the computer the card goes, and with all hooks off it does not come`() {
        talk()
        assertTrue(shows(ASKS))
        answer = FolderAnswer.YES
        tells()
        assertFalse(shows(ASKS))
        answer = FolderAnswer.NONE
        all = false
        tells()
        assertFalse(shows(ASKS))
        all = true
        tells()
        assertTrue("asked about anew", shows(ASKS))
        rule.runOnUiThread { core.away() }
        settle()
        assertFalse("nobody could answer now", shows(ASKS))
    }

    @Test
    fun `over the keyboard it is one line that takes neither the focus nor what is typed`() {
        answer = FolderAnswer.YES
        talk()
        field.performClick()
        field.performTextInput("Go on")
        rule.runOnUiThread { rule.activity.keyboard(520) }
        settle()
        answer = FolderAnswer.NONE
        tells()
        assertTrue(shows(ASKS) && !shows("audit.sh"))
        field.assertIsFocused()
        rule.onNodeWithContentDescription("Send").performClick()
        settle()
        assertTrue("nothing waits for the answer", core.asked.contains("send a Go on"))
        pause()
        press(ASKS)
        assertTrue("the line opens the whole of it", shows("./scripts/begin.sh") && shows("Do not run"))
    }

    @Test
    fun `a new task asks as soon as its folder is chosen, and without a folder nobody is asked`() {
        assertTrue("no folder, no question", core.asked.none { it.startsWith("watch hooks") })
        assertFalse(shows(ASKS))
        field.performClick()
        settle()
        rule.onAllNodesWithContentDescription("Folder to work in", substring = true).onFirst().performClick()
        settle()
        press("app")
        assertEquals("watch hooks ${HookTarget.Card(Here.Folder("/w/app"))}", core.asked.last { it.startsWith("watch hooks") })
        assertTrue(shows(ASKS))
        pause()
        rule.onNode(hasText("Run") and BUTTON).performTouchInput { click() }
        settle()
        assertEquals("the answer is for the folder that the computer names", listOf("answer $FOLDER YES"), changes)
        assertFalse(shows(ASKS))
        assertNull("nothing was started", core.asked.find { it.startsWith("start ") })
    }

    @Test
    fun `beside a request in the list a new task asks on one line`() {
        rule.runOnUiThread { core.tell(PhoneUpdate.Requests(listOf(request("r", "a")))) }
        settle()
        field.performClick()
        settle()
        rule.onAllNodesWithContentDescription("Folder to work in", substring = true).onFirst().performClick()
        settle()
        press("app")
        assertTrue(shows("Allow") && shows(ASKS))
        assertFalse(shows("audit.sh") || shows("Do not run"))
    }

    @OptIn(ExperimentalRoborazziApi::class)
    private fun picture(name: String) {
        System.getProperty("coy.pictures")?.let { captureScreenRoboImage(File(it, "$name.png").path) }
    }

    @Test
    @Config(qualifiers = "en-rUS-w320dp-h568dp-xhdpi", fontScale = 2f)
    fun `on the narrowest phone with the largest text everything can still be touched`() {
        off += "tidy"
        go(Place.Hooks("pc"))
        for (heard in listOf(GUARD, "Before a tool runs, guard.exe", TIDY)) {
            to(hasContentDescription(heard))
            val place = switchOf(heard).assertHeightIsAtLeast(48.dp).assertWidthIsAtLeast(48.dp).getUnclippedBoundsInRoot()
            assertTrue("$heard: $place", place.left >= 100.dp && place.right <= 320.dp)
        }
        picture("hooks-narrow-200")
        talk()
        val answers = listOf("Run", "Do not run").map { rule.onNode(hasText(it) and BUTTON).assertIsDisplayed().getUnclippedBoundsInRoot() }
        assertTrue("below each other: $answers", answers[0].bottom <= answers[1].top && answers.all { it.height >= 48.dp && it.right <= 320.dp })
        assertTrue("the field keeps its height", field.assertIsDisplayed().getUnclippedBoundsInRoot().run { height >= 48.dp && top >= answers[1].bottom })
        picture("hooks-ask-narrow-200")
    }

    @Test
    @Config(qualifiers = "en-rUS-w780dp-h360dp-land-xhdpi")
    fun `on a phone on its side the card is one line`() {
        talk()
        assertTrue(shows(ASKS) && !shows("audit.sh"))
        pause()
        press(ASKS)
        assertTrue(shows("./scripts/audit.sh"))
    }

    private companion object {
        const val FOLDER = "/home/me/work"
        const val GUARD = "Before a tool runs, guard.mjs, shell"
        const val TIDY = "After a tool has run, tidy.py, write"
        const val ASKS = "Run this folder's hooks"
        val SELECTABLE = SemanticsMatcher.keyIsDefined(SemanticsProperties.Selected)
        val BUTTON = SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button)
    }
}
