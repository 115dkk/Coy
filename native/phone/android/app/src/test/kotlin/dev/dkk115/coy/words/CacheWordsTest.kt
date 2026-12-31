package dev.dkk115.coy.words

import android.content.res.Resources
import dev.dkk115.coy.model.Cache
import dev.dkk115.coy.model.changesIn
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.time.ZoneId
import java.time.ZonedDateTime

/** The cases of the desktop's `cache_line.rs`, with the same words. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], application = android.app.Application::class)
class CacheWordsTest {
    private val now = ZonedDateTime.of(2026, 12, 23, 14, 32, 10, 0, ZoneId.systemDefault()).toInstant().toEpochMilli()
    private val minute = 60_000L

    @Before
    fun theClockHas24Hours() {
        in24Hours = { true }
    }

    @After
    fun nobodyHasAskedThePhone() {
        in24Hours = { null }
    }

    private fun words(language: String): Resources {
        RuntimeEnvironment.setQualifiers(language)
        return RuntimeEnvironment.getApplication().resources
    }

    /** What stands beside the word, and what below it. */
    private fun said(cache: Cache, language: String = "en-rUS", at: Long = now): Pair<String?, String> =
        words(language).let { words -> words.cacheSaid(cache, at).let { it.beside?.replace('\u00a0', ' ') to words.running(it.below).replace('\u00a0', ' ') } }

    private fun live(left: Long, keeps: Cache.Keeps? = null) = Cache(endsAt = now + left, keeps = keeps)

    @Test
    fun `the time that is left is in minutes, and at the end in seconds`() {
        for ((left, beside) in listOf(
            3_600_000L to "1h left",
            3_599_999L to "59m left",
            2_530_000L to "42m left",
            120_000L to "2m left",
            118_500L to "1m 59s left",
            1L to "1s left",
        )) {
            assertEquals("$left", beside to "", said(live(left)))
        }
        assertEquals("about 10m left", said(live(600_000).copy(about = true)).first)
        assertEquals("약 10분 남음", said(live(600_000).copy(about = true), "ko-rKR").first)
        assertEquals("47초 남음", said(live(47_000), "ko-rKR").first)
    }

    @Test
    fun `it says what is done before the end, and why nothing is`() {
        fun below(keeps: Cache.Keeps) = said(live(600_000, keeps)).second
        assertEquals("Coy refreshes it at 14:41.", below(Cache.Keeps.Refresh(now + 9 * minute)))
        assertEquals("Coy compacts the conversation at 14:41.", below(Cache.Keeps.Compact(now + 9 * minute)))
        assertEquals("The model tidies its context at 14:41.", below(Cache.Keeps.Tidy(now + 9 * minute)))
        assertEquals("Coy is refreshing it.", below(Cache.Keeps.Refresh(now)))
        assertEquals("Coy is compacting the conversation.", below(Cache.Keeps.Compact(now - 5)))
        assertEquals("The model is tidying its context.", below(Cache.Keeps.Tidy(now)))
        assertEquals("A summary is ready.", below(Cache.Keeps.Ready))
        assertEquals("the person knows", "", below(Cache.Keeps.Stopped(Cache.Stop.Off)))
        assertEquals("Another one would cost more than it saves.", below(Cache.Keeps.Stopped(Cache.Stop.Most)))
        val others = (Cache.Stop.entries - Cache.Stop.Off).map { below(Cache.Keeps.Stopped(it)) }
        assertTrue("$others", others.all { it.isNotEmpty() } && others.distinct().size == others.size)
    }

    @Test
    fun `what is due after the refreshes were stopped stands behind why they were`() {
        val due = live(600_000, Cache.Keeps.Tidy(now + 9 * minute))
        val stopped = "The refreshes are stopped. Your next message starts them again."
        assertEquals("$stopped The model tidies its context at 14:41.", said(due.copy(stopped = Cache.Stop.Off, held = true)).second)
        assertEquals("the person knows", "The model tidies its context at 14:41.", said(due.copy(stopped = Cache.Stop.Off)).second)
        val provider = said(due.copy(stopped = Cache.Stop.Provider)).second
        assertEquals("This provider's cache cannot be refreshed. The model tidies its context at 14:41.", provider)
        fun held(work: Cache.Work) = said(live(600_000, Cache.Keeps.Held(work))).second
        assertEquals(stopped, held(Cache.Work.Refresh))
        assertEquals("The compaction is cancelled. Your next message schedules it again.", held(Cache.Work.Compact))
        assertEquals("컨텍스트 정리가 취소되었습니다. 다음 메시지를 보내면 다시 예약됩니다.", said(live(600_000, Cache.Keeps.Held(Cache.Work.Tidy)), "ko-rKR").second)
    }

    @Test
    fun `what a change of the context leaves in the cache is told until it ends`() {
        val cache = Cache(gone = Cache.Gone.Rewritten, next = Cache.Next.AsIs, again = "33k", front = Cache.Front("11.8k", now + 9 * minute))
        val left = { language: String, at: Long -> words(language).cacheSaid(cache, at).left.map { it.replace('\u00a0', ' ') } }
        assertEquals(listOf("Cache left: about 11.8k", "until 14:41"), left("en-rUS", now))
        assertEquals("잔여 캐시: 약 11.8k", left("ko-rKR", now).first())
        assertEquals("gone" to "The context was changed since the last answer. Your next message sends it as it is now.", said(cache))
        assertEquals(9 * minute, changesIn(cache, now))
        assertEquals(emptyList<String>(), left("en-rUS", now + 9 * minute))
        assertNull("the conversation has a line of its own about it", words("en-rUS").cacheGone(cache, now))
    }

    @Test
    fun `it says how often it was refreshed`() {
        val warm = live(600_000, Cache.Keeps.Refresh(now + 9 * minute)).copy(refreshed = 3)
        assertEquals("Coy refreshes it at 14:41. Refreshes so far: 3.", said(warm).second)
        assertEquals("14:41에 캐시를 갱신합니다. 지금까지 캐시를 3회 갱신했습니다.", said(warm, "ko-rKR").second)
        val most = live(600_000, Cache.Keeps.Stopped(Cache.Stop.Most)).copy(refreshed = 19)
        assertEquals("Refreshes so far: 19. Another one would cost more than it saves.", said(most).second)
        val ended = most.copy(endsAt = now - minute, next = Cache.Next.Whole)
        assertEquals("Your next message sends the whole conversation again. Refreshes so far: 19.", said(ended).second)
        assertEquals("Refreshes so far: 1.", said(live(600_000).copy(refreshed = 1)).second)
    }

    @Test
    fun `what the next message meets is said once the cache is gone`() {
        val whole = "Your next message sends the whole conversation again."
        val ended = live(-minute, Cache.Keeps.Stopped(Cache.Stop.Most))
        assertEquals("ended at 14:31" to "", said(ended))
        assertEquals("ended at 14:31" to whole, said(ended.copy(next = Cache.Next.Whole)))
        val next = Cache.Next.entries.map { said(ended.copy(next = it)).second }
        assertEquals(
            listOf(
                "With your next message, the head first tidies its context.",
                "Your next message goes on from a summary of the conversation.",
                "Your next message goes on from the summary that was written before the end.",
                whole,
                "Your next message sends it as it is now.",
            ),
            next,
        )
        assertEquals("gone" to "", said(Cache(gone = Cache.Gone.Expired)))
        assertEquals("gone" to "The conversation goes on with another model. $whole", said(Cache(gone = Cache.Gone.Model, next = Cache.Next.Whole)))
        assertEquals(
            "gone" to "The context was changed since the last answer. Your next message sends it as it is now.",
            said(Cache(gone = Cache.Gone.Rewritten, next = Cache.Next.AsIs)),
        )
        val why = listOf(Cache.Gone.Provider, Cache.Gone.Account).map { said(Cache(gone = it)).second }
        assertEquals(listOf("The conversation goes on with another provider.", "The conversation goes on with another account."), why)
        assertEquals(null to "This provider does not say how long it holds the cache.", said(Cache(open = true, next = Cache.Next.HeadEdits, again = "310k")))
    }

    /** Somebody comes back the next morning, or looks at it shortly before midnight. */
    @Test
    fun `an end on another day has its day, and what is to come has the time alone`() {
        val ended = Cache(endsAt = now - 16 * 60 * minute)
        assertEquals("ended at Dec 22 22:32", said(ended).first)
        assertEquals("12월 22일 22:32에 만료됨", said(ended, "ko-rKR").first)
        assertEquals("Abgelaufen: 22. Dez. 22:32", said(ended, "de-rDE").first)
        val midnight = now + (9 * 60 + 20) * minute
        val late = Cache(endsAt = midnight + 40 * minute, keeps = Cache.Keeps.Refresh(midnight + 34 * minute))
        assertEquals("40m left" to "Coy refreshes it at 00:26.", said(late, at = midnight))
    }

    @Test
    fun `the line over the field is there once the cache is gone and there is enough to send`() {
        val en = words("en-rUS")
        val ended = live(-1).copy(next = Cache.Next.Whole, again = "310k")
        assertEquals(listOf("Cache expired", "310k tokens are sent anew"), en.cacheGone(ended, now))
        assertEquals(listOf("Cache expired"), en.cacheGone(ended.copy(next = null), now))
        val next = Cache.Next.entries.map { en.cacheGone(ended.copy(next = it), now)?.last() }
        val (tidies, summary, whole) = listOf("The head tidies its context first", "It goes on from a summary", "310k tokens are sent anew")
        assertEquals(listOf(tidies, summary, summary, whole, whole), next)
        // Another model never had it: nothing has expired there.
        assertEquals("Cache gone", en.cacheGone(ended.copy(gone = Cache.Gone.Model), now)?.first())
        assertEquals("Cache expired", en.cacheGone(ended.copy(gone = Cache.Gone.Expired), now)?.first())
        for (none in listOf(ended.copy(again = null), ended.copy(endsAt = now + 1), ended.copy(open = true))) assertNull(en.cacheGone(none, now))
        assertEquals(listOf("캐시 만료됨", "다음 메시지에 310k 토큰을 다시 보냅니다"), words("ko-rKR").cacheGone(ended, now))
    }

    /** One behind the other as each language writes them. */
    @Test
    fun `sentences follow each other without a space where the language has none`() {
        val gone = Cache(gone = Cache.Gone.Model, next = Cache.Next.Whole)
        assertTrue(said(gone, "zh-rCN").second.let { it.count { sign -> sign == '\u3002' } == 2 && ' ' !in it })
        assertTrue(said(gone, "ko-rKR").second.contains(". "))
    }
}
