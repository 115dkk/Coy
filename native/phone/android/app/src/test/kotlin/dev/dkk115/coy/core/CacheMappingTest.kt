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
        assertEquals(cache.copy(keeps = Cache.Keeps.Compact(700), next = Cache.Next.Summary), FakeCore.state(cache = summary).toModel().cache)
        val ready = view.copy(keeps = CacheKeeps.Ready, next = CacheNext.HELD)
        assertEquals(cache.copy(keeps = Cache.Keeps.Ready, next = Cache.Next.Held), FakeCore.state(cache = ready).toModel().cache)
        val lost = view.copy(gone = CacheGone.REWRITTEN, keeps = null, next = CacheNext.AS_IS)
        assertEquals(cache.copy(gone = Cache.Gone.Rewritten, keeps = null, next = Cache.Next.AsIs), FakeCore.state(cache = lost).toModel().cache)
        val stopped = view.copy(keeps = CacheKeeps.Stopped(CacheStopped.MOST), next = CacheNext.WHOLE, stopped = CacheStopped.MOST)
        val most = cache.copy(keeps = Cache.Keeps.Stopped(Cache.Stop.Most), next = Cache.Next.Whole, stopped = Cache.Stop.Most)
        assertEquals(most, FakeCore.state(cache = stopped).toModel().cache)
        val works = listOf(CacheWork.REFRESH to Cache.Work.Refresh, CacheWork.COMPACT to Cache.Work.Compact, CacheWork.TIDY to Cache.Work.Tidy)
        for ((resumes, work) in works) {
            val held = view.copy(keeps = CacheKeeps.Held(resumes), act = CacheAct.RESUME, held = true)
            val shown = cache.copy(keeps = Cache.Keeps.Held(work), act = Cache.Act.Resume, held = true)
            assertEquals(shown, FakeCore.state(cache = held).toModel().cache)
        }
        val tidy = view.copy(keeps = CacheKeeps.HeadEdits(700), stopped = CacheStopped.OFF, held = true, front = CacheFront("11.8k", 950))
        val due = cache.copy(keeps = Cache.Keeps.Tidy(700), stopped = Cache.Stop.Off, held = true, front = Cache.Front("11.8k", 950))
        assertEquals(due, FakeCore.state(cache = tidy).toModel().cache)
        assertNull(FakeCore.state(cache = view.copy(act = null)).toModel().cache!!.act)
    }
}
