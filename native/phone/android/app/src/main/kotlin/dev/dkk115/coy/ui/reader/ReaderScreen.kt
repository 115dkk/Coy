package dev.dkk115.coy.ui.reader

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.markdown.Block
import dev.dkk115.coy.model.LinePiece
import dev.dkk115.coy.model.SeenKind
import dev.dkk115.coy.model.SeenTrouble
import dev.dkk115.coy.ui.conversation.CopyAct
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Hairline
import dev.dkk115.coy.ui.parts.Hidden
import dev.dkk115.coy.ui.parts.IconAct
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.InnerShape
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.Notice
import dev.dkk115.coy.ui.parts.TopBar
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.bytes
import dev.dkk115.coy.words.text
import dev.dkk115.coy.ui.parts.Column as ReadingColumn

/** What there is to be seen of a file. */
@Immutable
sealed interface Seen {
    /**
     * [digits]: how many the largest number of a line has. [blocks]: what Markdown says; null for any other text, and where a part of it is too
     * long to be shown in one piece.
     */
    data class Text(val pieces: List<LinePiece>, val digits: Int, val blocks: List<Block>? = null, val rest: Rest = Rest.None) : Seen

    /** [width] and [height]: those of the original. [larger]: the same with more points. [isAsked]: no more of them are to be had. */
    data class Picture(val drawn: Drawn, val width: Int, val height: Int, val larger: Drawn? = null, val isAsked: Boolean = false) : Seen

    data class Document(val pages: PagesShown) : Seen

    /** It asks for a password. [isOpening]: one was typed, and the computer tries it. */
    data class Locked(val wrong: Boolean, val isOpening: Boolean = false) : Seen

    /** Something that a phone cannot show. */
    data class Nothing(val size: Long, val isPicture: Boolean = false) : Seen
}

/** What comes after the part of a text that is there. */
enum class Rest { None, Coming, Failed }

/** A file of a computer, and what is around it. */
@Immutable
data class ReaderShown(
    /** The computer's name. */
    val computer: String,
    val name: String,
    val folder: String,
    /** Null until it is found. */
    val kind: SeenKind? = null,
    val seen: Seen? = null,
    /** The line that was named. */
    val line: Int? = null,
    /** Why nothing is seen. */
    val trouble: SeenTrouble? = null,
    /** Why it was not read anew. What was seen before is seen still. */
    val stays: SeenTrouble? = null,
    /** It takes so long that somebody may ask themselves whether anything happens. */
    val isSlow: Boolean = false,
    /** It is read anew while it is seen. */
    val isRenewing: Boolean = false,
    /** All of it can be copied. */
    val copies: Boolean = false,
)

@Immutable
class ReaderActions(
    val back: () -> Unit = {},
    val again: () -> Unit = {},
    val copy: suspend () -> String? = { null },
    /** The person comes near the end of what is there. */
    val more: () -> Unit = {},
    val moreAgain: () -> Unit = {},
    val unlock: (String) -> Unit = {},
    /** They look closer at a picture than its points reach. */
    val larger: () -> Unit = {},
    /** Which pages are in sight, and which one is looked at by itself. */
    val sees: (IntRange) -> Unit = {},
    val enlarges: (Int?) -> Unit = {},
    val tryPage: (Int) -> Unit = {},
    /** The room there is, and how wide a page is in it. */
    val measured: (IntSize, Int) -> Unit = { _, _ -> },
)

/** Where the person is in the file, and how they look at it. */
@Stable
class ReaderState(val lines: LazyListState, val blocks: LazyListState, val pages: LazyListState, isSource: Boolean, hasArrived: Boolean, enlarged: Int?) {
    /** The source of a Markdown text, and not what it says. */
    var isSource by mutableStateOf(isSource)

    /** The named line was gone to. From then on the person goes where they want. */
    var hasArrived by mutableStateOf(hasArrived)

    /** The page that is looked at by itself. */
    var enlarged by mutableStateOf(enlarged)

    /** Back to all pages, at the one that was looked at last. */
    fun leavePage() {
        val at = enlarged ?: return
        if (pages.layoutInfo.visibleItemsInfo.none { it.index == at }) pages.requestScrollToItem(at)
        enlarged = null
    }
}

/** [line]: the one that was named. [enlarged]: the page that is looked at by itself to begin with. */
@Composable
fun rememberReaderState(line: Int?, enlarged: Int? = null): ReaderState {
    val lines = rememberLazyListState()
    val blocks = rememberLazyListState()
    val pages = rememberLazyListState()
    return rememberSaveable(
        saver =
            listSaver(
                { listOf(it.isSource, it.hasArrived, it.enlarged) },
                { (isSource, hasArrived, at) -> ReaderState(lines, blocks, pages, isSource as Boolean, hasArrived as Boolean, at as Int?) },
            ),
    ) { ReaderState(lines, blocks, pages, line != null, line == null, enlarged) }
}

/** A file of the computer, to be read. */
@Composable
fun ReaderScreen(shown: ReaderShown, actions: ReaderActions, modifier: Modifier = Modifier, state: ReaderState = rememberReaderState(shown.line)) {
    val top = WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)
    Column(modifier.fillMaxSize().background(Coy.colors.sheet).windowInsetsPadding(top)) {
        Bar(shown, actions) { if (state.enlarged == null) actions.back() else state.leavePage() }
        Hairline()
        if (shown.stays != null && shown.trouble == null) {
            val said = Modifier.padding(horizontal = Edge, vertical = 10.dp).semantics { liveRegion = LiveRegionMode.Polite }
            Text(text(if (shown.stays == SeenTrouble.Away) R.string.not_connected else R.string.reader_failed), said, Coy.colors.muted, style = Type.body)
            Hairline()
        }
        val density = LocalDensity.current
        Box(Modifier.weight(1f).fillMaxWidth().onSizeChanged { actions.measured(it, pageWidth(it.width, density)) }, Alignment.TopCenter) {
            val seen = shown.seen
            when {
                shown.trouble != null -> Trouble(shown.trouble, shown.computer, actions.again)
                seen is Seen.Text -> TextView(seen, shown.line, state, actions)
                seen is Seen.Picture -> PictureView(seen, shown.name, actions.larger)
                seen is Seen.Document -> PagesView(seen.pages, state, actions)
                seen is Seen.Locked -> Locked(seen, shown.isSlow, actions.unlock)
                seen is Seen.Nothing -> Nothing(seen, shown.name)
                shown.isSlow -> InTheMiddle { Waiting(shown.kind) }
            }
        }
    }
}

@Composable
private fun Bar(shown: ReaderShown, actions: ReaderActions, onBack: () -> Unit) {
    TopBar(
        shown.name,
        text(R.string.back),
        onBack,
        cut = TextOverflow.MiddleEllipsis,
        under =
            shown.folder.ifEmpty { null }?.let {
                // Its end says more than where the disk begins.
                { Text(it, color = Coy.colors.muted, style = Type.code, maxLines = 1, overflow = TextOverflow.StartEllipsis) }
            },
    ) {
        Row {
            if (shown.isRenewing) {
                Box(Modifier.size(TouchSize), Alignment.Center) { WorkingMark(size = 18.dp, color = Coy.colors.muted) }
            } else if (shown.seen != null && shown.seen !is Seen.Locked && shown.trouble == null) {
                IconAct(Icons.Again, text(R.string.page_reload), actions.again)
            }
            if (shown.copies && shown.trouble == null) CopyAct(text(R.string.reader_copy), what = actions.copy)
        }
    }
}

/** What is said in the place of a file. */
@Composable
private fun InTheMiddle(content: @Composable () -> Unit) {
    val below = WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom)
    Box(Modifier.fillMaxSize().windowInsetsPadding(below).verticalScroll(rememberScrollState()).padding(24.dp), Alignment.Center) {
        Column(Modifier.widthIn(max = 420.dp), Arrangement.spacedBy(10.dp), Alignment.CenterHorizontally) { content() }
    }
}

@Composable
private fun Waiting(kind: SeenKind?) {
    val colors = Coy.colors
    val loading = text(R.string.loading)
    if (kind == SeenKind.Document) {
        Row(Modifier.semantics(mergeDescendants = true) {}, Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            WorkingMark(color = colors.muted)
            Text(text(R.string.reader_preparing), color = colors.muted, style = Type.body.breaking)
        }
    } else {
        WorkingMark(Modifier.semantics { contentDescription = loading }, size = 20.dp, color = colors.muted)
    }
}

@Composable
private fun Nothing(seen: Seen.Nothing, name: String) = InTheMiddle {
    Glyph(if (seen.isPicture) Icons.Picture else Icons.File, size = 32.dp, tint = Coy.colors.muted)
    val what = if (seen.isPicture) R.string.reader_picture_unshown else R.string.reader_unshown
    Text(text(what), style = Type.entry.breaking, textAlign = TextAlign.Center)
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Text(name, color = Coy.colors.muted, style = Type.body.breaking, textAlign = TextAlign.Center)
        Text(LocalResources.current.bytes(seen.size), color = Coy.colors.muted, style = Type.body)
    }
}

/** A document that opens with its password alone. What is typed is kept by this page, and goes with it. */
@Composable
private fun Locked(seen: Seen.Locked, isSlow: Boolean, onOpen: (String) -> Unit) = InTheMiddle {
    val colors = Coy.colors
    val typed = remember { TextFieldState() }
    var isSeen by remember { mutableStateOf(false) }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    val open = { if (typed.text.isNotEmpty() && !seen.isOpening) onOpen(typed.text.toString()) }
    Glyph(Icons.Lock, size = 32.dp, tint = colors.muted)
    Text(text(R.string.reader_protected), style = Type.entry.breaking, textAlign = TextAlign.Center)
    val edge = if (seen.wrong && !seen.isOpening) colors.danger else colors.border
    Row(
        Modifier
            .padding(top = 6.dp)
            .fillMaxWidth()
            .heightIn(min = TouchSize)
            .clip(InnerShape)
            .background(colors.composer)
            .border(1.dp, edge, InnerShape)
            .padding(start = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Hidden(typed, text(R.string.password), isSeen, open, Modifier.weight(1f).focusRequester(focus), ImeAction.Go)
        IconAct(
            if (isSeen) Icons.Eye else Icons.EyeOff,
            text(if (isSeen) R.string.hide_password else R.string.show_password),
            { isSeen = !isSeen },
            tint = colors.muted,
        )
    }
    // It has its room before there is anything to be said, and the button stays where it is.
    Box(Modifier.fillMaxWidth().heightIn(min = 22.dp).semantics { liveRegion = LiveRegionMode.Polite }) {
        if (seen.isOpening) {
            if (isSlow) Waiting(SeenKind.Document)
        } else if (seen.wrong) {
            Text(text(R.string.reader_wrong_password), color = colors.danger, style = Type.body.breaking)
        }
    }
    Act(text(R.string.open_file), open, Modifier.fillMaxWidth(), Look.Filled, enabled = typed.text.isNotEmpty() && !seen.isOpening)
}

@Composable
private fun Trouble(why: SeenTrouble, computer: String, onAgain: () -> Unit) {
    val below = WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom)
    Column(
        Modifier
            .widthIn(max = ReadingColumn)
            .fillMaxWidth()
            .verticalScroll(rememberScrollState())
            .windowInsetsPadding(below)
            .padding(12.dp),
        Arrangement.spacedBy(12.dp),
    ) {
        val what =
            when (why) {
                SeenTrouble.OldComputer -> text(R.string.computer_must_update, computer)
                SeenTrouble.Gone -> text(R.string.file_gone)
                SeenTrouble.NotAFile -> text(R.string.reader_not_a_file)
                SeenTrouble.Outside -> text(R.string.reader_outside)
                SeenTrouble.Denied -> text(R.string.reader_denied)
                SeenTrouble.TooLarge -> text(R.string.reader_too_large)
                SeenTrouble.NoOffice -> text(R.string.reader_no_office)
                is SeenTrouble.Password -> text(R.string.reader_protected)
                SeenTrouble.Locked -> text(R.string.reader_locked)
                is SeenTrouble.Damaged -> text(R.string.reader_damaged)
                SeenTrouble.Away -> text(R.string.not_connected)
                SeenTrouble.Failed -> text(R.string.reader_failed)
            }
        // What the computer lacks can be seen to there meanwhile. All else stays as it is.
        val canHelp = why == SeenTrouble.Away || why == SeenTrouble.Failed || why == SeenTrouble.NoOffice
        val how = if (why == SeenTrouble.OldComputer) text(R.string.reader_old) else null
        Notice(what, how, button = if (canHelp) text(R.string.try_again) else null, onClick = onAgain)
        val detail = (why as? SeenTrouble.Damaged)?.detail?.trim().orEmpty()
        if (detail.isNotEmpty()) {
            SelectionContainer { Text(detail, Modifier.padding(horizontal = 14.dp), color = Coy.colors.muted, style = Type.code) }
        }
    }
}
