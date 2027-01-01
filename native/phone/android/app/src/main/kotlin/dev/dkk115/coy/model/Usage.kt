package dev.dkk115.coy.model

/** How full the context of a conversation is, and the sizes that it can have. Numbers of tokens come as they are written: `310k`. */
data class ContextUse(
    val used: String,
    /** So many can be used. */
    val window: String,
    /** Of a hundred. */
    val percent: Int,
    val nearlyFull: Boolean = false,
    /** From the smallest; none where there is nothing to choose, and until the computer was asked for them. */
    val sizes: List<ContextSize> = emptyList(),
    /** The size from the next message on, where that is another one. */
    val next: String? = null,
    /** A larger context uses up more of a plan. Else it costs more. */
    val byPlan: Boolean = false,
    /** A summary takes the place of a conversation that has no room. */
    val compacts: Boolean = true,
    /** [used] is the computer's estimate: the context was changed, and the provider has not counted it yet. */
    val estimated: Boolean = false,
)

data class ContextSize(
    val tokens: Long,
    val said: String,
    /** The model has it by itself. */
    val byDefault: Boolean = false,
    /** The next message goes with it. */
    val chosen: Boolean = false,
    /** The conversation has no room in it. */
    val tight: Boolean = false,
)

/** What was said so far was not put together. [why]: in the words of the provider that was to do it. */
data class Uncompacted(val why: String?)

/** Why the context was not emptied: there was nothing in it, or the computer did not do it. */
enum class Uncleared { Empty, Failed }

/** What the computer last said of the prompt cache. Moments are epoch milliseconds. */
data class Cache(
    val endsAt: Long? = null,
    /** The route declares the lifetime; no usage proved it. */
    val about: Boolean = false,
    val gone: Gone? = null,
    val open: Boolean = false,
    val keeps: Keeps? = null,
    /** Once the cache is gone. Null until the settings are known. */
    val next: Next? = null,
    /** Tokens sent anew on a miss, as written. */
    val again: String? = null,
    /** How often Coy has refreshed it in this conversation. */
    val refreshed: Int = 0,
    /** Null where nothing is to be stopped, and from a computer that cannot do it. */
    val act: Act? = null,
    /** Why it is not refreshed any more. Something may be due all the same ([keeps]). */
    val stopped: Stop? = (keeps as? Keeps.Stopped)?.why,
    /** The person has stopped it for this conversation. */
    val held: Boolean = keeps is Keeps.Held,
    /** What is left of it after the context was changed. */
    val front: Front? = null,
) {
    /** The tools and the instructions at the start of the request. [tokens]: as written. */
    data class Front(val tokens: String, val endsAt: Long)

    enum class Gone { Expired, Rewritten, Provider, Model, Account }

    sealed interface Keeps {
        /** From then on the computer is at it. */
        val at: Long? get() = null

        data class Refresh(override val at: Long) : Keeps

        data class Compact(override val at: Long) : Keeps

        /** The model takes out of its context what it needs no longer. */
        data class Tidy(override val at: Long) : Keeps

        /** An older Coy holds a summary for whoever comes back after the end. */
        data object Ready : Keeps

        data class Stopped(val why: Stop) : Keeps

        /** The person has stopped it for this conversation. [resumes]: what comes again once it is taken up. */
        data class Held(val resumes: Work) : Keeps

        /** What this is about: what is due, or what was stopped. */
        val work: Work
            get() =
                when (this) {
                    is Compact -> Work.Compact
                    is Tidy -> Work.Tidy
                    is Held -> resumes
                    is Refresh, Ready, is Stopped -> Work.Refresh
                }
    }

    enum class Work { Refresh, Compact, Tidy }

    /** [front], while it is there. */
    fun frontAt(nowMs: Long): Front? = front?.takeIf { it.endsAt > nowMs }

    /** What a person can do about it while the cache is there. */
    enum class Act { Stop, Resume }

    enum class Stop { Off, Provider, Most, Quota, Late, Missed, Failed }

    enum class Next { HeadEdits, Summary, Held, Whole }

    /**
     * From when on the person is told, unasked, that the time has run out. Where Coy means to do something before the end it is given a
     * minute more: the phone's clock may be ahead of the computer's, and the news that the cache lasts longer takes its way.
     */
    val toldFrom: Long? get() = if (keeps?.at == null) endsAt else endsAt?.plus(60_000)
}

sealed interface CacheNow {
    /** [due]: what comes before the end, and then the time is that until it, or null while it is done. Else the time is what is left. */
    data class Live(val time: Long?, val about: Boolean, val due: Cache.Work? = null) : CacheNow
    data class Ended(val at: Long?) : CacheNow
    data class Lost(val why: Cache.Gone) : CacheNow
    data object Open : CacheNow
}

/** Whole minutes, then seconds rounded up through the last one, in milliseconds (`coy_presentation::cache::shown_ms`). */
private fun shownMs(left: Long): Long = if (left <= 120_000) (left + 999) / 1_000 * 1_000 else left / 60_000 * 60_000

fun cacheNow(cache: Cache, nowMs: Long): CacheNow {
    val end = cache.endsAt
    val gone = cache.gone
    if (gone == Cache.Gone.Expired) return CacheNow.Ended(end)
    if (gone != null) return CacheNow.Lost(gone)
    if (cache.open || end == null) return CacheNow.Open
    if (end <= nowMs) return CacheNow.Ended(end)
    val keeps = cache.keeps
    val at = keeps?.at ?: return CacheNow.Live(shownMs(end - nowMs), cache.about)
    return CacheNow.Live((at - nowMs).takeIf { it > 0 }?.let(::shownMs), cache.about, keeps.work)
}

/** In how many milliseconds time alone makes that something else, as the desktop counts it (`changes_in`); null when it does no more. */
fun changesIn(cache: Cache, nowMs: Long): Long? {
    if (cacheNow(cache, nowMs) !is CacheNow.Live) return cache.frontAt(nowMs)?.let { it.endsAt - nowMs }
    // What is under way ends with word from the computer, or with the cache.
    val left = (cache.keeps?.at?.takeIf { it > nowMs } ?: cache.endsAt ?: return null) - nowMs
    return when {
        left <= 120_000 -> (left - 1) % 1_000 + 1

        // Two minutes say the same as so many seconds.
        left < 180_000 -> left - 120_000 + 1_000

        else -> left % 60_000 + 1
    }
}

/** What is left at the provider for whoever goes on with a conversation. Nothing is known of a model that runs on the computer. */
data class Plan(
    /** Those that a message to the model counts for. */
    val limits: List<PlanLimit>,
    /** In the order in which they are shown. */
    val amounts: List<PlanAmount>,
    /** When the provider said so (epoch ms). */
    val at: Long?,
) {
    /** The limits to be warned of. One whose time has come has started anew by [now]. */
    fun nearlyUsedUp(now: Long): List<PlanLimit> = limits.filter { it.nearlyUsedUp && (it.resetsAt == null || it.resetsAt > now) }

    /** For so long nobody has to say how old an answer is. */
    fun isRecent(now: Long): Boolean = at == null || now - at < RECENT_MS

    private companion object {
        const val RECENT_MS = 120_000L
    }
}

data class PlanLimit(
    /** How long it runs, in milliseconds; null where the provider has a word of its own for that, which is [label]. */
    val span: Long?,
    val label: String,
    /** The models it is for; none for all of them. */
    val models: List<String>,
    /** In percent. */
    val left: Int,
    val nearlyUsedUp: Boolean = false,
    /** When it starts anew (epoch ms). */
    val resetsAt: Long? = null,
) {
    /**
     * In how many milliseconds it starts anew, by the rule of the desktop (`Limit::resets_in`): whole minutes, or whole hours from a day on.
     * 0 when that is due.
     */
    fun resetsIn(now: Long): Long? {
        val left = ((resetsAt ?: return null) - now).coerceAtLeast(0)
        val step = if (left >= DAY) HOUR else MINUTE
        return (left + step - 1) / step * step
    }

    private companion object {
        const val MINUTE = 60_000L
        const val HOUR = 60 * MINUTE
        const val DAY = 24 * HOUR
    }
}

/** [left]: as it is written, `$12.50` or `8,938`; null when there is no end to it. */
data class PlanAmount(val kind: Kind, val left: String?) {
    enum class Kind {
        /** What somebody has paid in. */
        Balance,

        /** What a plan still has in money. */
        Remaining,
        Credits,
    }
}
