package dev.dkk115.coy.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Test

class CacheTest {
    @Test
    fun `the last two minutes count seconds up to the last millisecond`() {
        val cache = Cache(endsAt = 4_000_000, about = true)
        for ((left, minutes, seconds) in listOf(
            Triple(3_600_000L, 60L, 0),
            Triple(3_599_999L, 59L, 0),
            Triple(2_530_000L, 42L, 0),
            Triple(150_000L, 2L, 0),
            Triple(120_000L, 2L, 0),
            Triple(119_001L, 2L, 0),
            Triple(119_000L, 1L, 59),
            Triple(118_500L, 1L, 59),
            Triple(1_000L, 0L, 1),
            Triple(1L, 0L, 1),
        )) {
            assertEquals("$left", CacheNow.Live(minutes, seconds, true), cacheNow(cache, 4_000_000 - left))
        }
        assertEquals(CacheNow.Ended(4_000_000), cacheNow(cache, 4_000_000))
        assertEquals(CacheNow.Ended(4_000_000), cacheNow(cache, 4_000_001))
    }

    @Test
    fun `a loss the computer reports comes before the clock`() {
        assertEquals(CacheNow.Open, cacheNow(Cache(open = true), 1))
        assertEquals(CacheNow.Open, cacheNow(Cache(), 1))
        assertEquals(CacheNow.Ended(null), cacheNow(Cache(gone = Cache.Gone.Expired), 1))
        val cache = Cache(endsAt = 10_000)
        assertEquals(CacheNow.Live(0, 10, false), cacheNow(cache, 1))
        assertEquals(CacheNow.Ended(10_000), cacheNow(cache.copy(gone = Cache.Gone.Expired), 1))
        for (why in Cache.Gone.entries - Cache.Gone.Expired) {
            assertEquals(CacheNow.Lost(why), cacheNow(cache.copy(gone = why), 1))
            assertEquals(CacheNow.Lost(why), cacheNow(cache.copy(gone = why), 10_001))
        }
    }

    /** The desktop's own cases (`the_time_that_is_left_is_in_minutes_and_at_the_end_in_seconds`). */
    @Test
    fun `it says something else when it is said to, and not before`() {
        val cache = Cache(endsAt = 4_000_000)
        for ((left, wait) in listOf(
            3_600_000L to 1L,
            3_599_999L to 60_000L,
            2_530_000L to 10_001L,
            150_000L to 31_000L,
            120_000L to 1_000L,
            119_000L to 1_000L,
            118_500L to 500L,
            1_000L to 1_000L,
            1L to 1L,
        )) {
            val now = 4_000_000 - left
            assertEquals("$left", wait, changesIn(cache, now))
            assertEquals("$left", cacheNow(cache, now), cacheNow(cache, now + wait - 1))
            assertNotEquals("$left", cacheNow(cache, now), cacheNow(cache, now + wait))
        }
        // The moment to act comes before the next full minute, and once it is past it no longer counts.
        assertEquals(7_000L, changesIn(cache.copy(keeps = Cache.Keeps.Refresh(4_000_000 - 643_000)), 4_000_000 - 650_000))
        assertEquals(50_001L, changesIn(cache.copy(keeps = Cache.Keeps.Summary(4_000_000 - 651_000)), 4_000_000 - 650_000))
        for (over in listOf(cache.copy(gone = Cache.Gone.Model), cache.copy(open = true), Cache(), cache.copy(endsAt = 1))) assertNull(changesIn(over, 1))
    }
}
