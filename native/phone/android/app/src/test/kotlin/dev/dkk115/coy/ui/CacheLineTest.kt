package dev.dkk115.coy.ui

import android.content.res.Configuration
import android.os.Looper
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.lifecycle.Lifecycle
import dev.dkk115.coy.model.About
import dev.dkk115.coy.model.Cache
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.ContextUse
import dev.dkk115.coy.model.Conversation
import dev.dkk115.coy.model.Goal
import dev.dkk115.coy.model.GoalState
import dev.dkk115.coy.model.HowFar
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.PendingUndo
import dev.dkk115.coy.model.Progress
import dev.dkk115.coy.model.Reading
import dev.dkk115.coy.model.Run
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.Step
import dev.dkk115.coy.model.StepGroup
import dev.dkk115.coy.store.Outgoing
import dev.dkk115.coy.ui.conversation.CacheLine
import dev.dkk115.coy.ui.conversation.ConversationScreen
import dev.dkk115.coy.ui.conversation.Talk
import dev.dkk115.coy.ui.conversation.TalkActions
import dev.dkk115.coy.ui.conversation.UsageActions
import dev.dkk115.coy.ui.parts.LocalClock
import dev.dkk115.coy.ui.theme.CoyTheme
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.cacheGone
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.util.Locale

/** The line over the field that says that the prompt cache is gone, and the part of the sheet that it opens. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w411dp-h891dp-xhdpi")
class CacheLineTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    /** What the clock of the test has to be ahead by for a phone that slept. */
    private var slept = 0L
    private var asked = 0
    private val now get() = START + rule.mainClock.currentTime + slept

    private var talk by mutableStateOf(talk(gone))
    private var font = 1f
    private var looked = 0
    private val acts = ArrayList<Cache.Act>()
    private val field = TextFieldState()

    private fun talk(cache: Cache?, more: About.() -> About = { this }) = Talk(
        title = "Release",
        computer = Computer("pc", "Office", Link.Online("1")),
        folder = null,
        several = false,
        conversation =
            Conversation(
                SessionRef("pc", "a"),
                emptyList(),
                About("Release", false, null, emptyList(), null, ContextUse("310k", "500k", 62), cache = cache).more(),
                Reading.Open,
            ),
        cells = emptyList(),
    )

    private fun settle() = repeat(3) {
        shadowOf(Looper.getMainLooper()).idle()
        rule.waitForIdle()
    }

    private fun tell(next: Talk) {
        rule.runOnUiThread { talk = next }
        settle()
    }

    private fun pass(ms: Long) {
        rule.mainClock.advanceTimeBy(ms)
        settle()
    }

    private fun open(first: Talk = talk) {
        talk = first
        rule.setContent {
            val clock = {
                asked++
                now
            }
            CompositionLocalProvider(LocalDensity provides Density(LocalDensity.current.density, font), LocalClock provides clock) {
                CoyTheme { ConversationScreen(talk, field, TalkActions(usage = UsageActions(look = { looked++ }, cache = { acts += it }))) }
            }
        }
        settle()
    }

    private val line = SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button) and hasText("Cache ", substring = true)

    private fun stands() = rule.onAllNodes(line).fetchSemanticsNodes().isNotEmpty()

    private fun said() = rule.onNode(line).fetchSemanticsNode().config.getOrNull(SemanticsProperties.Text)?.joinToString()

    private fun bounds(what: SemanticsMatcher): Rect = rule.onNode(what).fetchSemanticsNode().boundsInRoot

    /** The keyboard comes, so high, or goes. */
    private fun keys(high: Int) {
        val told = WindowInsetsCompat.Builder().setInsets(WindowInsetsCompat.Type.ime(), Insets.of(0, 0, 0, high)).build()
        rule.runOnUiThread { ViewCompat.dispatchApplyWindowInsets(rule.activity.window.decorView, told) }
        settle()
    }

    /** All that the sheet says of the cache, which is one thing to a screen reader. */
    private fun sheet() = rule
        .onNode(hasText("Cache") and hasAnyAncestor(isDialog()))
        .fetchSemanticsNode()
        .config[SemanticsProperties.Text]
        .joinToString(" | ")
        .replace('\u00a0', ' ')

    @Test
    fun `it is one phrase that nobody is called to, and a tap opens the sheet`() {
        open()
        assertEquals("Cache expired, 310k tokens are sent anew", said())
        val node = rule.onNode(line).fetchSemanticsNode()
        assertNull("it is no warning", node.config.getOrNull(SemanticsProperties.LiveRegion))
        assertEquals("Show more", node.config[SemanticsActions.OnClick].label)
        assertTrue("a finger finds it", with(rule.density) { node.size.height.toDp().value } >= 48f)
        rule.onNode(line).performClick()
        settle()
        assertEquals("Cache | gone | Your next message sends the whole conversation again.", sheet())
        assertEquals("as from the ring", 1, looked)
    }

    @Test
    fun `it stands only where the cache is gone and the next message pays for it`() {
        open()
        val live = gone.copy(gone = null, endsAt = now + HOUR)
        for ((why, cache) in listOf(
            "nothing known" to null,
            "small" to gone.copy(again = null),
            "warm" to live,
            "open" to Cache(open = true, again = "310k"),
        )) {
            tell(talk(cache))
            assertTrue(why, !stands())
        }
        tell(talk(live.copy(endsAt = now - 1)))
        assertTrue(stands())
        tell(talk(gone.copy(gone = Cache.Gone.Model)))
        assertEquals("Cache gone, 310k tokens are sent anew", said())
        tell(talk(gone.copy(next = null)))
        assertEquals("the settings are not read yet", "Cache expired", said())
    }

    @Test
    fun `it goes with a message, and does not come before the computer says how things are`() {
        open()
        val message = Outgoing("o", "pc", "a", null, false, "Go on", now, Outgoing.State.Going, "o")
        val rest = talk(gone)
        val not =
            mapOf(
                "a turn runs" to talk(gone) { copy(working = true) },
                "a message is on its way" to rest.copy(outgoing = listOf(message)),
                "the computer is away" to rest.copy(computer = Computer("pc", "Office", Link.Reconnecting())),
                "it is only being opened" to rest.copy(conversation = rest.conversation?.copy(state = Reading.Opening)),
                "the computer goes on by itself" to talk(gone) { copy(goesOnAt = now + HOUR) },
                "an undo waits" to rest.copy(undo = PendingUndo("op", waits = true, told = null)),
            )
        for ((why, other) in not) {
            tell(other)
            assertTrue(why, !stands())
            tell(rest)
            assertTrue("after: $why", stands())
        }
        // One that the computer did not take is on no way, and goes again only when the person says so.
        tell(rest.copy(outgoing = listOf(message.copy(state = Outgoing.State.Refused))))
        assertTrue(stands())
    }

    @Test
    fun `there are never three lines over the field`() {
        open()
        val two =
            mapOf(
                "steps" to talk(gone) { copy(progress = steps) },
                "a goal" to talk(gone) { copy(goal = aim) },
                "a run" to talk(gone) { copy(runs = listOf(run)) },
            )
        for ((what, other) in two) {
            tell(other)
            assertTrue(what, stands())
        }
        tell(talk(gone) { copy(progress = steps, goal = aim) })
        assertTrue(!stands())
        tell(talk(gone) { copy(runs = listOf(run, run.copy(id = "s"))) })
        assertTrue(!stands())
        // While somebody types there is one at most.
        keys(KEYS)
        tell(talk(gone) { copy(progress = steps) })
        assertTrue(!stands())
        tell(talk(gone))
        assertTrue(stands())
    }

    @Test
    fun `at a large text it stands alone, and not over the keyboard`() {
        font = 2f
        open()
        assertTrue(stands())
        tell(talk(gone) { copy(progress = steps) })
        assertTrue(!stands())
        tell(talk(gone))
        keys(KEYS)
        assertTrue(!stands())
    }

    @Test
    @Config(qualifiers = "en-rUS-w360dp-h640dp-xhdpi")
    fun `a small phone has no room for it over the keyboard`() {
        open()
        assertTrue(stands())
        keys(KEYS)
        assertTrue(!stands())
    }

    @Test
    @Config(qualifiers = "de-rDE-w320dp-h568dp-xhdpi")
    fun `on the narrowest phone at twice the text the field keeps its room under it`() {
        font = 2f
        open(talk(null))
        val before = bounds(hasSetTextAction())
        tell(talk(gone))
        assertEquals("Cache abgelaufen, 310k Token werden neu gesendet", said())
        assertEquals(before, bounds(hasSetTextAction()))
        assertTrue("${bounds(line)}", bounds(line).bottom <= before.top && bounds(line).top > bounds(hasText("Release")).bottom)
    }

    /** What it says is never cut, so its words have to be short in all languages. */
    @Test
    fun `it is no higher than a finger needs on the narrowest phone, and has three lines at most at twice the text`() {
        val languages = listOf("en", "de", "es", "fr", "it", "ja", "ko", "pt-BR", "ru", "vi", "zh-Hans-CN", "zh-Hant-TW")
        val said = Cache.Next.entries.flatMap { next -> listOf(gone, gone.copy(gone = Cache.Gone.Model)).map { it.copy(next = next) } }
        var shown by mutableStateOf(emptyList<String>())
        var wide by mutableStateOf(320)
        rule.setContent {
            CompositionLocalProvider(LocalDensity provides Density(LocalDensity.current.density, if (wide == 320) 1f else 2f)) {
                // The field has 12 dp on each side of it.
                CoyTheme { Box(Modifier.width((wide - 24).dp)) { if (shown.isNotEmpty()) CacheLine(shown, {}) } }
            }
        }
        val lines = Type.meta.lineHeight.value * 2 * 3
        val high =
            languages.flatMap { language ->
                val configuration = Configuration(rule.activity.resources.configuration).apply { setLocale(Locale.forLanguageTag(language)) }
                val words = rule.activity.createConfigurationContext(configuration).resources
                said.flatMap { cache ->
                    listOf(320 to 48f, 360 to lines).mapNotNull { (width, most) ->
                        rule.runOnUiThread {
                            shown = words.cacheGone(cache, now)!!
                            wide = width
                        }
                        settle()
                        val height = rule.onNode(line or SemanticsMatcher.keyIsDefined(SemanticsActions.OnClick)).fetchSemanticsNode().size.height
                        val dp = with(rule.density) { height.toDp().value }
                        // A line of Chinese or Japanese is a hair higher than the others.
                        if (dp > most + 2) "$language $width ${shown.joinToString(" ")}: $dp" else null
                    }
                }
            }
        assertEquals(emptyList<String>(), high.distinct())
    }

    @Test
    fun `it comes by itself when the time runs out, and nothing that is touched moves`() {
        val steps = hasText("Steps done: ", substring = true)
        val long = List(30) { "Line $it" }.joinToString("\n")
        open()
        for ((high, typed, more) in listOf(Triple(0, "", true), Triple(0, long, false), Triple(KEYS, "Go", false), Triple(KEYS, long, false))) {
            keys(high)
            rule.runOnUiThread { field.edit { replace(0, length, typed) } }
            tell(talk(gone.copy(gone = null, endsAt = now + 90_500)) { if (more) copy(progress = this@CacheLineTest.steps) else this })
            assertTrue("$high", !stands())
            pass(89_000)
            assertTrue("it is not said early", !stands())
            val before = bounds(hasSetTextAction()) to if (more) bounds(steps) else null
            pass(2_000)
            assertTrue("$high ${typed.length}", stands())
            assertEquals("$high ${typed.length}", before, bounds(hasSetTextAction()) to if (more) bounds(steps) else null)
            assertTrue(bounds(line).bottom <= bounds(hasSetTextAction()).top)
        }
    }

    /** Else the line would come before each refresh on a phone whose clock is ahead, and go with it. */
    @Test
    fun `a cache that Coy is about to refresh is not said to be gone in the same moment`() {
        val live = gone.copy(gone = null, endsAt = now + 30_000)
        for (keeps in listOf(Cache.Keeps.Refresh(now + 10_000), Cache.Keeps.Compact(now + 10_000))) {
            val cache = live.copy(endsAt = now + 30_000, keeps = keeps)
            if (keeps is Cache.Keeps.Refresh) open(talk(cache)) else tell(talk(cache))
            pass(60_000)
            assertTrue("$keeps", !stands())
            tell(talk(cache.copy(endsAt = now + HOUR)))
            pass(MINUTE)
            assertTrue("it was refreshed", !stands())
            tell(talk(cache.copy(gone = Cache.Gone.Expired)))
            assertTrue("the computer says so itself", stands())
            tell(talk(cache.copy(endsAt = now + 1_000)))
            pass(62_000)
            assertTrue("no news came of it", stands())
        }
        // Where nothing is to be done any more there is nothing to wait for.
        for (keeps in listOf(Cache.Keeps.Ready, Cache.Keeps.Stopped(Cache.Stop.Most))) {
            tell(talk(live.copy(endsAt = now + 1_000, keeps = keeps)))
            assertTrue(!stands())
            pass(2_000)
            assertTrue("$keeps", stands())
        }
    }

    @Test
    fun `whoever comes back to the app after an hour is told at once`() {
        open(talk(gone.copy(gone = null, endsAt = now + HOUR / 2)))
        assertTrue(!stands())
        rule.activityRule.scenario.moveToState(Lifecycle.State.CREATED)
        // A phone that sleeps counts nothing, and none of its waits ends.
        slept = HOUR
        rule.activityRule.scenario.moveToState(Lifecycle.State.RESUMED)
        settle()
        assertTrue(stands())
    }

    @Test
    fun `the renewal is stopped and taken up again, for as long as the cache is there`() {
        val live = Cache(now + 42 * MINUTE, keeps = Cache.Keeps.Refresh(now + 36 * MINUTE), act = Cache.Act.Stop)
        open(talk(live))
        rule.onNode(SemanticsMatcher.expectValue(SemanticsProperties.ContentDescription, listOf("Context 62% used"))).performClick()
        settle()
        rule.onNodeWithText("Stop refreshing").performClick()
        val held = live.copy(keeps = Cache.Keeps.Held(Cache.Work.Refresh), act = Cache.Act.Resume)
        tell(talk(held))
        assertTrue(sheet(), sheet().endsWith("The refreshes are stopped. Your next message starts them again."))
        rule.onNodeWithText("Refresh again").performClick()
        assertEquals(listOf(Cache.Act.Stop, Cache.Act.Resume), acts)
        // What somebody has chosen in its place has words of its own.
        tell(talk(live.copy(keeps = Cache.Keeps.Compact(now + 36 * MINUTE))))
        rule.onNodeWithText("Cancel the compaction").assertExists()
        tell(talk(held.copy(keeps = Cache.Keeps.Held(Cache.Work.Compact))))
        rule.onNodeWithText("Schedule it again").assertExists()
        // After the refreshes the last thing that is due can be stopped too.
        tell(talk(live.copy(keeps = Cache.Keeps.Tidy(now + 36 * MINUTE), stopped = Cache.Stop.Off, held = true)))
        rule.onNodeWithText("Cancel the tidying").assertExists()
        // An older computer cannot do it, and there is nothing to be had once the cache is gone.
        tell(talk(live.copy(act = null)))
        rule.onNodeWithText("Stop refreshing").assertDoesNotExist()
        tell(talk(held))
        pass(43 * MINUTE)
        rule.onNodeWithText("Refresh again").assertDoesNotExist()
    }

    @Test
    fun `the sheet counts down, and is drawn anew only for that`() {
        open(talk(gone.copy(gone = null, endsAt = now + 42 * MINUTE + 30_000, keeps = Cache.Keeps.Stopped(Cache.Stop.Late))))
        rule.onNode(SemanticsMatcher.expectValue(SemanticsProperties.ContentDescription, listOf("Context 62% used"))).performClick()
        settle()
        assertEquals("Cache | 42m left | There is not enough time left to refresh it.", sheet())
        asked = 0
        pass(20 * MINUTE)
        assertTrue(sheet(), sheet().startsWith("Cache | 22m left"))
        // The screen itself asks each twenty seconds for the times that it tells, in two places.
        assertTrue("asked $asked times", asked <= 2 * 60 + 25)
        pass(20 * MINUTE + 31_000)
        assertTrue(sheet(), sheet().startsWith("Cache | 1m 5"))
        val before = sheet()
        pass(1_000)
        assertTrue(before != sheet())
        pass(2 * MINUTE)
        assertTrue(sheet(), sheet().startsWith("Cache | ended at ") && sheet().endsWith(" | Your next message sends the whole conversation again."))
    }

    private val steps =
        Progress(
            HowFar(2, 7, "Write the notes"),
            Progress.Pace.Rests,
            listOf(StepGroup(StepGroup.Heading.None, listOf(Step("s", "Write the notes", null, Step.State.InHand)))),
        )
    private val aim = Goal("All tests pass", GoalState.Paused, turns = 1, limitMs = null, usedMs = 0, runsSince = null)
    private val run = Run("r", "Links", 1, 5, 0, START)

    private companion object {
        const val START = 1_798_000_320_000L
        const val MINUTE = 60_000L
        const val HOUR = 60 * MINUTE

        /** As high as a keyboard is, in pixels. */
        const val KEYS = 2 * 262

        val gone = Cache(gone = Cache.Gone.Expired, next = Cache.Next.Whole, again = "310k")
    }
}
