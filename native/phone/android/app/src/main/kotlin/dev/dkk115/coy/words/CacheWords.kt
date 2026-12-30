package dev.dkk115.coy.words

import android.content.res.Resources
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Cache
import dev.dkk115.coy.model.CacheNow
import dev.dkk115.coy.model.cacheNow

// How the prompt cache of a conversation stands, in the words of the desktop's `cache_line.rs` and by the same cases.

/** [beside]: what stands beside the word "Cache"; null where nothing is known of the time. [below]: the sentences under it. */
data class CacheSaid(val beside: String?, val below: List<String>)

/** Sentences one behind the other. */
fun Resources.running(sentences: List<String>): String = sentences.joinToString(if (language == "ja" || language.startsWith("zh")) "" else " ")

fun Resources.cacheSaid(cache: Cache, now: Long): CacheSaid {
    val stand = cacheNow(cache, now)
    val said = said(stand, cache, now)
    val count = listOfNotNull(cache.refreshed.takeIf { it > 0 }?.let { text(R.string.cache_refreshed, "$it") })
    // What comes next is read first, but that another one does not pay follows from the count.
    val first = stand is CacheNow.Live && cache.keeps == Cache.Keeps.Stopped(Cache.Stop.Most)
    return said.copy(below = if (first) count + said.below else said.below + count)
}

private fun Resources.said(stand: CacheNow, cache: Cache, now: Long): CacheSaid = when (stand) {
    is CacheNow.Live -> {
        val left = elapsed((stand.minutes * 60 + stand.seconds) * 1_000)
        CacheSaid(text(if (stand.about) R.string.cache_left_about else R.string.cache_left, left), listOfNotNull(cache.keeps?.let { kept(it, now) }))
    }

    is CacheNow.Ended -> {
        val ended = stand.at?.let { text(R.string.cache_ended, dayAndTime(it, now)) }
        CacheSaid(ended ?: text(R.string.cache_gone), listOfNotNull(cache.next?.let(::nextWords)))
    }

    is CacheNow.Lost -> {
        val why =
            when (stand.why) {
                Cache.Gone.Rewritten -> text(R.string.cache_rewritten)
                Cache.Gone.Provider -> text(R.string.cache_other_provider)
                Cache.Gone.Model -> text(R.string.cache_other_model)
                Cache.Gone.Account -> text(R.string.cache_other_account)
                Cache.Gone.Expired -> null
            }
        CacheSaid(text(R.string.cache_gone), listOfNotNull(why, cache.next?.let(::nextWords)))
    }

    CacheNow.Open -> {
        CacheSaid(null, listOf(text(R.string.cache_open)))
    }
}

/** What Coy does before the end, or why it does nothing. */
private fun Resources.kept(keeps: Cache.Keeps, now: Long): String? = when (keeps) {
    // It is to come within the hour or so that a cache lasts: the time of day tells which one, also past midnight.
    is Cache.Keeps.Refresh -> {
        if (keeps.at <= now) text(R.string.cache_refresh_now) else text(R.string.cache_refresh_at, clock(keeps.at))
    }

    is Cache.Keeps.Summary -> {
        if (keeps.at <= now) text(R.string.cache_summary_now) else text(R.string.cache_summary_at, clock(keeps.at))
    }

    Cache.Keeps.Ready -> {
        text(R.string.cache_ready)
    }

    is Cache.Keeps.Held -> {
        text(if (keeps.summary) R.string.cache_summary_cancelled else R.string.cache_refresh_stopped)
    }

    is Cache.Keeps.Stopped -> {
        when (keeps.why) {
            // The person knows.
            Cache.Stop.Off -> null

            Cache.Stop.Provider -> text(R.string.cache_refresh_provider)

            Cache.Stop.Most -> text(R.string.cache_refresh_most)

            Cache.Stop.Quota -> text(R.string.cache_refresh_quota)

            Cache.Stop.Late -> text(R.string.cache_refresh_late)

            Cache.Stop.Missed -> text(R.string.cache_refresh_missed)

            Cache.Stop.Failed -> text(R.string.cache_refresh_failed)
        }
    }
}

private fun Resources.nextWords(next: Cache.Next): String = text(
    when (next) {
        Cache.Next.HeadEdits -> R.string.cache_tidies
        Cache.Next.Summary -> R.string.cache_summary
        Cache.Next.Held -> R.string.cache_held
        Cache.Next.Whole -> R.string.cache_whole
        Cache.Next.AsIs -> R.string.cache_as_is
    },
)

/**
 * The same in short, for the line over the field: that the cache is gone, and what the next message meets, where that is known. Null while
 * there is one, where nobody knows, and where the context is too small to matter.
 */
fun Resources.cacheGone(cache: Cache, now: Long): List<String>? {
    val again = cache.again ?: return null
    if (cache.gone == null && now < (cache.toldFrom ?: return null)) return null
    val gone =
        when (cacheNow(cache, now)) {
            is CacheNow.Ended -> R.string.cache_line_expired
            is CacheNow.Lost -> R.string.cache_line_gone
            is CacheNow.Live, CacheNow.Open -> return null
        }
    val next =
        when (cache.next) {
            Cache.Next.HeadEdits -> text(R.string.cache_line_tidies)
            Cache.Next.Summary, Cache.Next.Held -> text(R.string.cache_line_summary)
            Cache.Next.Whole, Cache.Next.AsIs -> text(R.string.cache_line_whole, again)
            null -> null
        }
    return listOfNotNull(text(gone), next)
}
