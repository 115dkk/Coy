package dev.dkk115.coy.ui.reader

import androidx.compose.runtime.Immutable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asAndroidBitmap
import dev.dkk115.coy.model.SeenException
import dev.dkk115.coy.model.SeenPage
import dev.dkk115.coy.model.SeenTrouble
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.math.roundToInt

/** What is there of a document. */
@Immutable
data class PagesShown(
    val count: Int,
    /** How high a page is for its width, where that is known. */
    val shapes: Map<Int, Float>,
    val sheets: Map<Int, ImageBitmap> = emptyMap(),
    /** Those that could not be made. */
    val missing: Set<Int> = emptySet(),
    /** One that takes longer than a moment. */
    val awaited: Int? = null,
    /** The page that is looked at enlarged, with more points than in [sheets]. */
    val sharp: Pair<Int, ImageBitmap>? = null,
) {
    /** One that has not come yet is taken to be like the first. */
    fun shape(page: Int): Float = shapes[page] ?: shapes[0] ?: 1f
}

/** As many points as the computer makes of a page at most. */
internal const val SHARPEST = 2_400

/** How much the pages take that are held. One of a phone has some seven megabytes, one of a tablet twenty. */
private const val HELD_BYTES = 48L shl 20

/** How long nothing is said of something that is on its way. */
internal const val PATIENCE_MS = 500L

/** A page that only passes by is not asked for. */
private const val CALM_MS = 90L
private const val AGAIN_MS = 3_000L

/**
 * Which pages are to be there, the one that is wanted most first: those in sight, the next one, the one before. Those beside them only as far as
 * [room] goes, with how many [bytes] each takes.
 */
internal fun wanted(seen: IntRange, count: Int, room: Long, bytes: (Int) -> Long): List<Int> {
    val sight = seen.filter { it in 0 until count }
    var left = room - sight.sumOf(bytes)
    val beside =
        listOf(seen.last + 1, seen.first - 1).filter { page ->
            val fits = page in 0 until count && bytes(page) <= left
            if (fits) left -= bytes(page)
            fits
        }
    return sight + beside
}

/** Which of the pages that are [held] are let go, with how many bytes each takes: the farthest first, and never one of those that are [wanted]. */
internal fun surplus(held: Map<Int, Long>, wanted: List<Int>, seen: IntRange, room: Long): Set<Int> {
    var left = room - wanted.sumOf { held[it] ?: 0 }
    return held.keys
        .filter { it !in wanted }
        .sortedBy { maxOf(seen.first - it, it - seen.last) }
        .filterTo(HashSet()) {
            left -= held.getValue(it)
            left < 0
        }
}

/**
 * The pages of one document as they come from the computer. [ask]: for a page, as wide as it is told, and with the password that opened it.
 * [widthNow]: how wide a page is on the screen, in its points; 0 before that is known.
 */
@Stable
internal class Pages(
    private val ask: suspend (page: Int, width: Int, password: String?) -> SeenPage,
    private val draw: suspend (ByteArray) -> ImageBitmap?,
    private val widthNow: () -> Int,
) {
    /** A page that is held. [width]: as it was asked for. [of]: what the document was then. */
    private class Sheet(val image: ImageBitmap, val width: Int, val of: String) {
        val bytes = image.asAndroidBitmap().allocationByteCount.toLong()
    }

    private data class Wish(val page: Int, val width: Int, val sharp: Boolean = false, val anew: Boolean = false)

    var shown by mutableStateOf<PagesShown?>(null)
        private set

    /** Why there is nothing to be seen. */
    var trouble by mutableStateOf<SeenTrouble?>(null)
        private set

    /** Why what is seen could not be read anew. */
    var unread by mutableStateOf<SeenTrouble?>(null)
        private set

    /** A password is needed, and whether the last one was wrong; null when none is asked for. */
    var asksPassword by mutableStateOf<Boolean?>(null)
        private set
    var isOpening by mutableStateOf(false)
        private set

    /** It may be another by now. The first page, which every document has, says so, and how many there are. */
    var isStale by mutableStateOf(true)
        private set
    private var sheets by mutableStateOf<Map<Int, Sheet>>(emptyMap())
    private var sharp by mutableStateOf<Pair<Int, Sheet>?>(null)
    private var revision by mutableStateOf<String?>(null)
    private var isPaused by mutableStateOf(false)
    private var seen by mutableStateOf(0..0)
    private val width get() = widthNow()
    private var enlarged by mutableStateOf<Int?>(null)

    /** The enlarged page has to do with the points that it has. */
    private var isDull by mutableStateOf(false)

    // Nothing else has it, and it goes with the place.
    private var password: String? = null

    /** Which are in sight. */
    fun sees(pages: IntRange) {
        seen = pages
    }

    /** [page]: the one that is looked at by itself; null when that is over. */
    fun enlarges(page: Int?) {
        enlarged = page
        isDull = false
        if (page == null) sharp = null
        publish()
    }

    fun again() {
        trouble = null
        unread = null
        isPaused = false
        isStale = true
    }

    /** The computer is there again. */
    fun returned() = if (trouble == SeenTrouble.Away) again() else isPaused = false

    fun tryPage(page: Int) = shown?.let { shown = it.copy(missing = it.missing - page) }

    fun unlock(typed: String) {
        password = typed
        isOpening = true
        again()
    }

    /** Nobody looks at it now. */
    fun rest() {
        sheets = emptyMap()
        sharp = null
        publish()
    }

    /** Asks for what is wanted, one page after the other, for as long as it runs. */
    suspend fun work() {
        while (true) {
            snapshotFlow { next() }.first { it != null }
            if (shown != null) delay(CALM_MS)
            next()?.let { get(it) }
            if (isPaused) {
                withTimeoutOrNull(AGAIN_MS) { snapshotFlow { isPaused }.first { !it } }
                isPaused = false
            }
        }
    }

    private fun room() = (HELD_BYTES - (sharp?.second?.bytes ?: 0)).coerceAtLeast(0)

    private fun wanted(shown: PagesShown) = wanted(enlarged?.let { it..it } ?: seen, shown.count, room()) { page ->
        sheets[page]?.takeIf { it.width == width }?.bytes ?: (4L * width * (width * shown.shape(page)).roundToInt())
    }

    private fun next(): Wish? {
        if (width == 0 || isPaused || trouble != null || (asksPassword != null && !isOpening)) return null
        val shown = shown
        if (isStale || shown == null) return Wish(0, width, anew = true)
        val large = enlarged
        if (large != null && !isDull && sharp?.let { it.first == large && it.second.of == revision } != true) {
            return Wish(large, SHARPEST, sharp = true)
        }
        return wanted(shown).firstOrNull { it !in shown.missing && !isThere(it) }?.let { Wish(it, width) }
    }

    private fun isThere(page: Int) = sheets[page]?.let { it.of == revision && it.width == width } == true

    private fun isWanted(wish: Wish) = when {
        // A document is made ready once, however the phone is turned meanwhile.
        wish.anew -> true

        wish.sharp -> wish.page == enlarged

        else -> wish.width == width && shown?.let { wish.page in wanted(it) } == true
    }

    private suspend fun get(wish: Wish) = coroutineScope {
        val going = launch { fetch(wish) }
        val patience =
            launch {
                delay(PATIENCE_MS)
                shown = shown?.copy(awaited = wish.page)
            }
        val other =
            launch {
                snapshotFlow { isWanted(wish) }.first { !it }
                going.cancel()
            }
        going.join()
        patience.cancel()
        other.cancel()
        shown = shown?.copy(awaited = null)
    }

    private suspend fun fetch(wish: Wish) {
        val page =
            try {
                ask(wish.page, wish.width, password)
            } catch (refused: SeenException) {
                return refuse(wish, refused.why)
            }
        val image = draw(page.bytes) ?: return refuse(wish, SeenTrouble.Damaged(""))
        put(wish, page, Sheet(image, wish.width, page.revision))
    }

    private fun put(wish: Wish, page: SeenPage, sheet: Sheet) {
        val before = shown
        val same = revision == page.revision
        // Those of another revision keep their place until the new ones come.
        val shapes = before?.shapes.orEmpty().filterKeys { it < page.count && (same || it in sheets) }
        revision = page.revision
        trouble = null
        unread = null
        asksPassword = null
        isOpening = false
        if (wish.anew) isStale = false
        if (wish.sharp) sharp = wish.page to sheet else sheets = sheets + (wish.page to sheet)
        val now =
            PagesShown(
                page.count,
                shapes + (wish.page to page.height / page.width.toFloat()),
                missing = if (same) before?.missing.orEmpty() else emptySet(),
            )
        shown = now
        val far = surplus(sheets.mapValues { it.value.bytes }, wanted(now), enlarged?.let { it..it } ?: seen, room())
        sheets = sheets.filterKeys { it < page.count && it !in far }
        publish()
    }

    private fun publish() {
        shown = shown?.copy(sheets = sheets.mapValues { it.value.image }, sharp = sharp?.let { (page, sheet) -> page to sheet.image })
    }

    private fun refuse(wish: Wish, why: SeenTrouble) {
        val typed = isOpening
        isOpening = false
        when {
            why is SeenTrouble.Password -> {
                // Nobody has typed the one that opened what the file was before.
                asksPassword = why.wrong && typed
                password = null
                shown = null
                sheets = emptyMap()
                sharp = null
            }

            why == SeenTrouble.Away && shown != null -> {
                isPaused = true
                if (wish.anew) unread = why
            }

            wish.sharp -> {
                isDull = true
            }

            // The document may be another by now, with fewer pages.
            !wish.anew -> {
                shown = shown?.let { it.copy(missing = it.missing + wish.page) }
                isStale = true
            }

            why == SeenTrouble.Failed && shown != null -> {
                unread = why
                isStale = false
            }

            else -> {
                trouble = why
                shown = null
                sheets = emptyMap()
                sharp = null
            }
        }
    }
}
