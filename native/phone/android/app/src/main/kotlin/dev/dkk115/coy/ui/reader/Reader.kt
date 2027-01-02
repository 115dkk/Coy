package dev.dkk115.coy.ui.reader

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.unit.IntSize
import dev.dkk115.coy.core.Cores
import dev.dkk115.coy.markdown.Block
import dev.dkk115.coy.markdown.MarkdownText
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.SeenException
import dev.dkk115.coy.model.SeenFile
import dev.dkk115.coy.model.SeenKind
import dev.dkk115.coy.model.SeenTrouble
import dev.dkk115.coy.model.TextLines
import dev.dkk115.coy.ui.Place
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.time.Duration.Companion.seconds

/** The files that the person has opened, each for as long as its place is on their way: also the password of a document, which nothing else keeps. */
internal class Readers(private val make: (Place.File) -> Reader) {
    private val all = HashMap<Place.File, Reader>()

    fun of(place: Place.File): Reader = all.getOrPut(place) { make(place) }

    /** Forgets those whose place is not among [places]. */
    fun keep(places: List<Place>) = (all.keys - places.toSet()).forEach { all.remove(it)?.end() }
}

/** One file, from its path to what is seen of it. [making]: where a text is cut and a picture is decoded. */
@Stable
internal class Reader(private val place: Place.File, private val cores: Cores, over: CoroutineScope, private val making: CoroutineDispatcher) {
    private val scope = CoroutineScope(over.coroutineContext + SupervisorJob(over.coroutineContext.job))
    private val computer = place.ref.computer
    private var going: Job? = null

    /** One part of a text at a time: each says where the next one begins. */
    private val turn = Mutex()

    var file by mutableStateOf<SeenFile?>(null)
        private set

    /** What there is to be seen, but for the pages of a document. */
    private var content by mutableStateOf<Seen?>(null)
    private var failed by mutableStateOf<SeenTrouble?>(null)
    private var unread by mutableStateOf<SeenTrouble?>(null)
    private var isReading by mutableStateOf(false)
    private var text: Text? = null
    private var pages by mutableStateOf<Pages?>(null)
    private var room by mutableStateOf(IntSize.Zero)
    private var pageWidth by mutableIntStateOf(0)

    /** So many pieces and blocks are wanted at once: as far as the person was when the app was ended. */
    private var least = 0 to 0

    val seen: Seen?
        get() {
            val pages = pages ?: return content
            pages.asksPassword?.let { return Seen.Locked(it, pages.isOpening) }
            return pages.shown?.let(Seen::Document)
        }
    val trouble: SeenTrouble? get() = failed ?: pages?.trouble

    /** Why what is seen is not as new as the person wanted it. */
    val stays: SeenTrouble? get() = unread ?: pages?.unread

    /** It is read once more while it is seen. */
    val isRenewing: Boolean get() = (isReading && content != null) || pages?.run { isStale && shown != null } == true

    /** What is copied has to go through the phone's clipboard in one piece. */
    val copies: Boolean get() = content is Seen.Text && (file?.size ?: 0) in 1..MOST_COPIED

    fun open(pieces: Int, blocks: Int) {
        if (going != null) return
        least = pieces to blocks
        again()
    }

    fun again() {
        if (pages != null && failed == null) return pages!!.again()
        // As much as there was, so that the person stays where they are.
        (content as? Seen.Text)?.let { least = it.pieces.lastIndex to (it.blocks?.lastIndex ?: 0) }
        going?.cancel()
        // Whoever presses for another try sees that there is one.
        failed = null
        isReading = true
        going =
            scope.launch {
                try {
                    val found = find()
                    when (found.kind) {
                        SeenKind.Text, SeenKind.Markdown -> {
                            read(found)
                        }

                        SeenKind.Picture -> {
                            look(found)
                        }

                        SeenKind.Document -> {
                            show(
                                found,
                                pages = Pages({ page, width, password -> cores.filePage(computer, found, page, width, password) }, ::still) { pageWidth },
                            )
                        }

                        SeenKind.Other -> {
                            show(found, Seen.Nothing(found.size))
                        }
                    }
                } catch (refused: SeenException) {
                    val passes = refused.why == SeenTrouble.Away || refused.why == SeenTrouble.Failed
                    if (content != null && passes) unread = refused.why else show(file, trouble = refused.why)
                }
                isReading = false
            }
    }

    /** The computer is there again. */
    fun returned() {
        pages?.returned()
        if (failed == SeenTrouble.Away || unread == SeenTrouble.Away) again()
        if ((content as? Seen.Text)?.rest == Rest.Failed) more()
    }

    fun unlock(typed: String) = pages?.unlock(typed)

    /** Asks for the pages of a document, for as long as it runs. */
    suspend fun work() = snapshotFlow { pages }.collectLatest { it?.work() }

    /** [page]: how wide the page of a document is in this [room], in points of the screen. */
    fun measured(room: IntSize, page: Int) {
        this.room = room
        pageWidth = page
    }

    fun rest() = pages?.rest()

    fun sees(pages: IntRange) = this.pages?.sees(pages)

    fun enlarges(page: Int?) = pages?.enlarges(page)

    fun tryPage(page: Int) = pages?.tryPage(page)

    fun end() = scope.cancel()

    private fun show(file: SeenFile?, content: Seen? = null, pages: Pages? = null, trouble: SeenTrouble? = null) {
        this.file = file
        this.content = content
        this.pages = pages
        failed = trouble
        unread = null
        if (content !is Seen.Text) text = null
    }

    private suspend fun find(): SeenFile {
        // When the app starts where it was left, the way to the computer is still being made.
        withTimeoutOrNull(REACHING) {
            cores.computers.first { all -> all.find { it.id == computer }?.link !is Link.Connecting }
        }
        return cores.findFile(place.ref, place.path)
    }

    // A text.

    private inner class Text(val file: SeenFile) {
        val lines = TextLines(file.name)
        private val markdown = if (file.kind == SeenKind.Markdown) MarkdownText(files = true) else null
        var blocks: List<Block>? = null
            private set
        var next: Int? = 0
            private set
        private var digits = 0

        /** Reads one more part. False: it is no text. */
        suspend fun part(): Boolean {
            val part = cores.fileText(computer, file, next ?: return true)
            if (part.binary) return false
            withContext(making) {
                lines.add(part.text)
                // A paragraph of a megabyte cannot be laid out. As its source it comes in pieces.
                blocks = if (lines.longest > LONGEST_PARAGRAPH) null else markdown?.read(lines.text)
            }
            next = part.next
            return true
        }

        fun has(line: Int?, pieces: Int, blocks: Int): Boolean {
            val last = lines.pieces.lastOrNull()
            return (line == null || (last != null && last.number > line)) && lines.pieces.size > pieces && (this.blocks?.size ?: Int.MAX_VALUE) > blocks
        }

        fun seen(rest: Rest = if (next == null) Rest.None else Rest.Coming): Seen.Text {
            // The room for the numbers is that of the last one, as near as it can be told: it must not grow while somebody reads.
            val known = lines.pieces.lastOrNull()?.number ?: 1
            val all = if (next == null) known.toLong() else known * file.size / lines.length.coerceAtLeast(1)
            digits = maxOf(digits, 2, maxOf(known.toLong(), all).toString().length)
            return Seen.Text(lines.pieces, digits, blocks, rest)
        }
    }

    private suspend fun read(found: SeenFile) {
        val fresh = Text(found)
        do {
            if (!fresh.part()) return show(found, Seen.Nothing(found.size))
        } while (fresh.next != null && !fresh.has(place.line, least.first, least.second))
        text = fresh
        show(found, fresh.seen())
    }

    /** Reads on, for whoever comes near the end of what is there. */
    fun more() {
        if (!isReading && !turn.isLocked) scope.launch { on() }
    }

    /** Why the last part did not come. */
    private var unfinished: SeenTrouble? = null

    private suspend fun on(): Boolean = turn.withLock {
        val text = text ?: return false
        if (text.next == null) return true
        content = text.seen()
        try {
            text.part()
            if (this.text === text) content = text.seen()
            true
        } catch (refused: SeenException) {
            if (this.text === text) content = text.seen(Rest.Failed)
            unfinished = refused.why
            false
        }
    }

    /** The computer has let go of where the next part begins, or the file is another one by now: it is read from its beginning. */
    fun onAgain() {
        val before = text ?: return
        scope.launch { if (!on() && text === before) again() }
    }

    /** All of a text, as it is in the file; null when it could not be read to its end. */
    suspend fun whole(): String? {
        while (text?.next != null) {
            if (on()) continue
            unread = unfinished
            return null
        }
        return text?.lines?.text
    }

    // A picture.

    private suspend fun look(found: SeenFile) {
        val room = snapshotFlow { room }.first { it.width > 0 && it.height > 0 }
        val picture = cores.filePicture(computer, found, room.width, room.height)
        val drawn = withContext(making) { drawn(picture.bytes) }
        if (drawn == null) show(found, Seen.Nothing(found.size, isPicture = true)) else show(found, Seen.Picture(drawn, picture.width, picture.height))
    }

    private var larger: Job? = null

    /** The person looks closer than the points reach that were sent. It is asked for once. */
    fun larger() {
        val now = content as? Seen.Picture ?: return
        val found = file ?: return
        // One of lines has no size of its own: the computer draws it as large as it is asked to.
        val hasMore = found.name.endsWith(".svg", ignoreCase = true) || maxOf(now.width, now.height) > maxOf(now.drawn.width, now.drawn.height)
        if (now.isAsked || !hasMore) return
        content = now.copy(isAsked = true)
        larger?.cancel()
        larger =
            scope.launch {
                val picture =
                    try {
                        cores.filePicture(computer, found, LONGEST_SIDE, LONGEST_SIDE)
                    } catch (_: SeenException) {
                        // What is there can be looked at all the same.
                        return@launch
                    }
                val drawn = withContext(making) { drawn(picture.bytes) } ?: return@launch
                (content as? Seen.Picture)?.takeIf { it.drawn === now.drawn }?.let { content = it.copy(larger = drawn) }
            }
    }

    private suspend fun still(bytes: ByteArray) = withContext(making) { drawn(bytes)?.still }

    private companion object {
        val REACHING = 8.seconds
        const val LONGEST_PARAGRAPH = 20_000

        /** Android hands it over in one piece of a megabyte at most, in which a letter may take two bytes. */
        const val MOST_COPIED = 400_000L
    }
}
