package dev.dkk115.coy.core

import dev.dkk115.coy.model.Cache
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class CacheMappingTest {
    @Test
    fun `each cache update replaces what stood beside the context`() {
        assertNull(FakeCore.state().toModel().cache)
        val view = CacheView(900, true, null, false, CacheKeeps.Refresh(800), CacheAct.STOP, CacheNext.HEAD_EDITS, "310k", 12u)
        val cache = Cache(900, true, null, false, Cache.Keeps.Refresh(800), Cache.Next.HeadEdits, "310k", 12, Cache.Act.Stop)
        assertEquals(cache, FakeCore.state(cache = view).toModel().cache)
        val summary = view.copy(keeps = CacheKeeps.Summary(700), next = CacheNext.SUMMARY)
        assertEquals(cache.copy(keeps = Cache.Keeps.Summary(700), next = Cache.Next.Summary), FakeCore.state(cache = summary).toModel().cache)
        val ready = view.copy(keeps = CacheKeeps.Ready, next = CacheNext.HELD)
        assertEquals(cache.copy(keeps = Cache.Keeps.Ready, next = Cache.Next.Held), FakeCore.state(cache = ready).toModel().cache)
        val lost = view.copy(gone = CacheGone.REWRITTEN, keeps = null, next = CacheNext.AS_IS)
        assertEquals(cache.copy(gone = Cache.Gone.Rewritten, keeps = null, next = Cache.Next.AsIs), FakeCore.state(cache = lost).toModel().cache)
        val stopped = view.copy(keeps = CacheKeeps.Stopped(CacheStopped.MOST), next = CacheNext.WHOLE)
        assertEquals(cache.copy(keeps = Cache.Keeps.Stopped(Cache.Stop.Most), next = Cache.Next.Whole), FakeCore.state(cache = stopped).toModel().cache)
        for (summary in listOf(false, true)) {
            val held = view.copy(keeps = CacheKeeps.Held(summary), act = CacheAct.RESUME)
            val shown = cache.copy(keeps = Cache.Keeps.Held(summary), act = Cache.Act.Resume)
            assertEquals(shown, FakeCore.state(cache = held).toModel().cache)
        }
        assertNull(FakeCore.state(cache = view.copy(act = null)).toModel().cache!!.act)
    }
}
