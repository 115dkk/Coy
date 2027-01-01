package dev.dkk115.coy.words

import android.content.res.Resources
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Cache
import dev.dkk115.coy.model.CacheNow
import dev.dkk115.coy.model.cacheNow

// How the prompt cache of a conversation stands, in the words of the desktop's `cache_line.rs` and by the same cases.

/**
 * [beside]: what stands beside the word "Cache"; null where nothing is known of the time. [below]: the sentences under it. [left]: how much of
 * it is left all the same, and until when.
 */
data class CacheSaid(val beside: String?, val below: List<String>, val left: List<String> = emptyList())

/** Sentences one behind the other. */
fun Resources.running(sentences: List<String>): String = sentences.joinToString(if (language == "ja" || language.startsWith("zh")) "" else " ")

fun Resources.cacheSaid(cache: Cache, now: Long): CacheSaid {
    val stand = cacheNow(cache, now)
    val said = said(stand, cache, now)
    val count = listOfNotNull(cache.refreshed.takeIf { it > 0 }?.let { text(R.string.cache_refreshed, "$it") })
    // What comes next is read first, but that another one does not pay follows from the count.
    val first = stand is CacheNow.Live && cache.stopped == Cache.Stop.Most
    return said.copy(below = if (first) count + said.below else said.below + count)
}

private fun Resources.said(stand: CacheNow, cache: Cache, now: Long): CacheSaid = when (stand) {
    is CacheNow.Live -> {
        val time = stand.time?.let(::elapsed)
        val words =
            when (stand.due) {
                null -> if (stand.about) R.string.cache_left_about else R.string.cache_left
                Cache.Work.Refresh -> if (time == null) R.string.cache_refresh_now else R.string.cache_refresh_in
                Cache.Work.Compact -> if (time == null) R.string.cache_compact_now else R.string.cache_compact_in
                Cache.Work.Tidy -> if (time == null) R.string.cache_tidy_now else R.string.cache_tidy_in
            }
        CacheSaid(if (time == null) text(words) else text(words, time), listOfNotNull(kept(cache)?.let { text(it) }))
    }

    is CacheNow.Ended -> {
        val ended = stand.at?.let { text(R.string.cache_ended, dayAndTime(it, now)) }
        CacheSaid(ended ?: text(R.string.cache_gone), listOfNotNull(cache.next?.let(::nextWords)))
    }

    is CacheNow.Lost -> {
        val why =
            when (stand.why) {
                // The line in the conversation says what was changed.
                Cache.Gone.Rewritten -> null

                Cache.Gone.Provider -> text(R.string.cache_other_provider)

                Cache.Gone.Model -> text(R.string.cache_other_model)

                Cache.Gone.Account -> text(R.string.cache_other_account)

                Cache.Gone.Expired -> null
            }
        val left =
            cache.frontAt(now)?.let {
                listOf(text(R.string.cache_rest, it.tokens), text(R.string.cache_rest_until, dayAndTime(it.endsAt, now)))
            }
        val beside = if (stand.why == Cache.Gone.Rewritten) R.string.cache_anew else R.string.cache_gone
        CacheSaid(text(beside), listOfNotNull(why, cache.next?.let(::nextWords)), left.orEmpty())
    }

    CacheNow.Open -> {
        CacheSaid(null, listOf(text(R.string.cache_open)))
    }
}

/** Why it is not refreshed any more. */
private fun kept(cache: Cache): Int? {
    val keeps = cache.keeps
    return when {
        keeps is Cache.Keeps.Held -> {
            when (keeps.resumes) {
                Cache.Work.Refresh -> R.string.cache_refresh_stopped
                Cache.Work.Compact -> R.string.cache_compact_cancelled
                Cache.Work.Tidy -> R.string.cache_tidy_cancelled
            }
        }

        keeps == Cache.Keeps.Ready -> {
            R.string.cache_ready
        }

        cache.held -> {
            R.string.cache_refresh_stopped
        }

        else -> {
            ((keeps as? Cache.Keeps.Stopped)?.why ?: cache.stopped)?.words()
        }
    }
}

private fun Cache.Stop.words(): Int? = when (this) {
    // The person knows.
    Cache.Stop.Off -> null

    Cache.Stop.Provider -> R.string.cache_refresh_provider

    Cache.Stop.Most -> R.string.cache_refresh_most

    Cache.Stop.Quota -> R.string.cache_refresh_quota

    Cache.Stop.Late -> R.string.cache_refresh_late

    Cache.Stop.Missed -> R.string.cache_refresh_missed

    Cache.Stop.Failed -> R.string.cache_refresh_failed
}

private fun Resources.nextWords(next: Cache.Next): String = text(
    when (next) {
        Cache.Next.HeadEdits -> R.string.cache_tidies
        Cache.Next.Summary -> R.string.cache_summary
        Cache.Next.Held -> R.string.cache_held
        Cache.Next.Whole -> R.string.cache_whole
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

            // The line in the conversation says that its context was changed, and what to.
            is CacheNow.Lost -> if (cache.gone == Cache.Gone.Rewritten) return null else R.string.cache_line_gone

            is CacheNow.Live, CacheNow.Open -> return null
        }
    val next =
        when (cache.next) {
            Cache.Next.HeadEdits -> text(R.string.cache_line_tidies)
            Cache.Next.Summary, Cache.Next.Held -> text(R.string.cache_line_summary)
            Cache.Next.Whole -> text(R.string.cache_line_whole, again)
            null -> null
        }
    return listOfNotNull(text(gone), next)
}
