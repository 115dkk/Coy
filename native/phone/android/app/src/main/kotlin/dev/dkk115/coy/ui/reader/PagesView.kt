package dev.dkk115.coy.ui.reader

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.ui.parts.InnerShape
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.LocalMotion
import dev.dkk115.coy.ui.theme.Tokens
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text
import kotlinx.coroutines.delay
import kotlin.math.roundToInt

private val Beside = 8.dp
private val Between = 10.dp
private val Widest = 900.dp

/** How wide the page of a document is in so much [room], both in points of the screen. */
internal fun pageWidth(room: Int, density: Density): Int = with(density) { minOf(room - 2 * Beside.roundToPx(), Widest.roundToPx()).coerceAtLeast(0) }

/** Paper does not get dark with the app, nor does what is written on it. */
private val Paper = Color.White
private val Pencil = Tokens.Light.muted

/** The pages of a document below each other, and one of them by itself after a press on it. */
@Composable
internal fun PagesView(pages: PagesShown, state: ReaderState, actions: ReaderActions, signed: Boolean = false) {
    /** Where the page was pressed. */
    var part by remember { mutableStateOf<Offset?>(null) }
    Box(Modifier.fillMaxSize().background(if (Coy.colors.dark) Coy.colors.sheet else Coy.colors.layer2)) {
        val enlarged = state.enlarged
        if (enlarged == null) {
            AllPages(pages, state.pages, actions, signed) { page, at ->
                part = at
                state.enlarged = page
            }
        } else {
            BackHandler(onBack = state::leavePage)
            OnePage(pages, enlarged.coerceIn(0, pages.count - 1), part, actions) { state.enlarged = it }
        }
    }
    LaunchedEffect(state.enlarged) { actions.enlarges(state.enlarged) }
}

@Composable
private fun AllPages(pages: PagesShown, list: LazyListState, actions: ReaderActions, signed: Boolean, onOpen: (Int, Offset) -> Unit) {
    var room by remember { mutableStateOf(0) }
    val density = LocalDensity.current
    val width = pageWidth(room, density)
    LaunchedEffect(list) {
        snapshotFlow { list.layoutInfo.visibleItemsInfo.let { all -> if (all.isEmpty()) null else all.first().index..all.last().index } }
            .collect { if (it != null) actions.sees(it) }
    }
    val below = WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom).asPaddingValues().calculateBottomPadding()
    Box(Modifier.fillMaxSize().onSizeChanged { room = it.width }) {
        if (width == 0) return@Box
        LazyColumn(
            Modifier.fillMaxSize(),
            list,
            PaddingValues(top = Between, bottom = below + Between),
            verticalArrangement = Arrangement.spacedBy(Between),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            items(pages.count, { it }) { page ->
                var pressed by remember { mutableStateOf(Offset(0.5f, 0.5f)) }
                val says = text(R.string.reader_page, page + 1, pages.count)
                // To the point as wide as the picture that was asked for: letters get blurred when it is scaled.
                val size = with(density) { Size(width.toFloat(), (width * pages.shape(page)).roundToInt().toFloat()).toDpSize() }
                Sheet(
                    pages,
                    page,
                    pages.sheets[page],
                    actions.tryPage,
                    Modifier
                        .size(size)
                        .semantics { contentDescription = says }
                        .pointerInput(Unit) {
                            awaitEachGesture {
                                val at = awaitFirstDown(requireUnconsumed = false).position
                                pressed = Offset(at.x / this.size.width, at.y / this.size.height)
                            }
                        }.clickable(null, null) { onOpen(page, pressed) },
                )
            }
        }
        val at by remember(list, pages.count) { derivedStateOf { list.current(pages.count) } }
        Sign(at, pages.count, list.isScrollInProgress, signed)
    }
}

/** The page that the person is at: the one in the middle of the screen, but the first at the beginning and the last at the end. */
private fun LazyListState.current(count: Int): Int {
    if (!canScrollBackward) return 0
    if (!canScrollForward) return count - 1
    val middle = (layoutInfo.viewportStartOffset + layoutInfo.viewportEndOffset) / 2
    return layoutInfo.visibleItemsInfo.lastOrNull { it.offset <= middle }?.index ?: firstVisibleItemIndex
}

/** One page, or the room for it. */
@Composable
private fun Sheet(pages: PagesShown, page: Int, image: ImageBitmap?, onTry: (Int) -> Unit, modifier: Modifier = Modifier) {
    Box(modifier.background(Paper).border(1.dp, Coy.colors.borderMuted), Alignment.Center) {
        if (image != null) {
            Image(image, null, Modifier.fillMaxSize(), contentScale = ContentScale.FillBounds)
        } else if (page in pages.missing) {
            Column(Modifier.padding(16.dp), Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally) {
                Text(text(R.string.reader_page_unshown), color = Pencil, style = Type.body.breaking, textAlign = TextAlign.Center)
                // In the ink of the paper, which the app's own may not be.
                Box(
                    Modifier.clip(InnerShape).clickable(role = Role.Button) { onTry(page) }.heightIn(min = TouchSize).padding(horizontal = 16.dp),
                    Alignment.Center,
                ) { Text(text(R.string.try_again), color = Tokens.Light.accent, style = Type.button) }
            }
        } else if (pages.awaited == page) {
            WorkingMark(size = 20.dp, color = Pencil)
        }
    }
}

/** Which page it is, for as long as the person goes through them and a moment longer. [stays]: it is always there. */
@Composable
private fun BoxScope.Sign(page: Int, count: Int, moves: Boolean, stays: Boolean = false) {
    var isSeen by remember { mutableStateOf(stays) }
    LaunchedEffect(moves, page) {
        if (stays) return@LaunchedEffect
        if (moves) {
            isSeen = true
        } else {
            delay(SIGN_MS)
            isSeen = false
        }
    }
    val colors = Coy.colors
    val motion = LocalMotion.current
    AnimatedVisibility(
        isSeen,
        Modifier.align(Alignment.TopCenter).padding(top = 12.dp),
        enter = if (motion) fadeIn() else EnterTransition.None,
        exit = if (motion) fadeOut() else ExitTransition.None,
    ) {
        // Every page says by itself which one it is.
        Text(
            "${page + 1} / $count",
            Modifier
                .background(colors.text.copy(alpha = 0.82f), CircleShape)
                .padding(horizontal = 12.dp, vertical = 5.dp)
                .clearAndSetSemantics {},
            color = colors.sheet,
            style = Type.meta,
        )
    }
}

private const val SIGN_MS = 1_200L

/** How much larger than in the document a page is that was pressed. */
private const val CLOSER = 2f

/** One page by itself, and the others to its sides. [part]: where it was pressed; null for the whole of it. */
@Composable
private fun OnePage(pages: PagesShown, first: Int, part: Offset?, actions: ReaderActions, onPage: (Int) -> Unit) {
    val from = remember { first }
    val pager = rememberPagerState(from) { pages.count }
    // Whoever comes back to it from another page sees the whole of it.
    var pressed by remember { mutableStateOf(part) }
    LaunchedEffect(pager) {
        snapshotFlow { pager.settledPage }.collect {
            if (it != from) pressed = null
            onPage(it)
        }
    }
    var room by remember { mutableStateOf(0) }
    val density = LocalDensity.current
    Box(Modifier.fillMaxSize().onSizeChanged { room = it.width }) {
        if (room == 0) return@Box
        HorizontalPager(pager, pageSpacing = 16.dp) { page ->
            val zoom = remember { Zoom() }
            val isNear by remember { derivedStateOf { zoom.isEnlarged } }
            Zoomable(
                Size(SHARPEST * 2f, SHARPEST * 2f * pages.shape(page)),
                text(R.string.reader_page, page + 1, pages.count),
                zoom = zoom,
                edge = Beside,
                begins = pressed?.takeIf { page == from }?.let { it to pageWidth(room, density) * CLOSER },
            ) {
                val sheet = pages.sheets[page]
                val sharp = pages.sharp?.takeIf { it.first == page }?.second
                Sheet(pages, page, if (isNear) sharp ?: sheet else sheet ?: sharp, actions.tryPage, Modifier.fillMaxSize())
            }
        }
        Sign(pager.currentPage, pages.count, pager.isScrollInProgress)
    }
}
