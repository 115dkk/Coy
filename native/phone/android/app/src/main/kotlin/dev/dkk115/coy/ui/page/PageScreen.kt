package dev.dkk115.coy.ui.page

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.PageTrouble
import dev.dkk115.coy.model.shortAddress
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Hairline
import dev.dkk115.coy.ui.parts.IconAct
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Notice
import dev.dkk115.coy.ui.parts.largeText
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text
import dev.dkk115.coy.ui.parts.Column as ReadingColumn

/** A page of a computer, and what is around it. */
@Immutable
data class PageShown(
    /** The computer's name. */
    val computer: String,
    val address: String,
    /** Null while the page has not said one. */
    val title: String? = null,
    /** How much of it is there, from 0 to 1. */
    val loaded: Float = 1f,
    val trouble: PageTrouble? = null,
    /** It has offered a file that cannot be kept. */
    val hasOffered: Boolean = false,
)

@Immutable
data class PageActions(val close: () -> Unit = {}, val reload: () -> Unit = {}, val again: () -> Unit = {})

/** A page that a program on the computer serves to itself. [page]: the browser, which the system draws. */
@Composable
fun PageScreen(shown: PageShown, actions: PageActions, modifier: Modifier = Modifier, page: @Composable () -> Unit) {
    Column(modifier.fillMaxSize().background(Coy.colors.sheet).windowInsetsPadding(WindowInsets.safeDrawing)) {
        Bar(shown, actions)
        Box(Modifier.fillMaxWidth()) {
            Hairline()
            if (shown.trouble == null && shown.loaded < 1f) Box(Modifier.fillMaxWidth(shown.loaded).height(2.dp).background(Coy.colors.accent))
        }
        if (shown.hasOffered) {
            Text(text(R.string.page_unsaved), Modifier.padding(horizontal = Edge, vertical = 10.dp), color = Coy.colors.muted, style = Type.body)
            Hairline()
        }
        Box(Modifier.weight(1f).fillMaxWidth(), Alignment.TopCenter) {
            if (shown.trouble == null) {
                page()
            } else {
                Column(Modifier.widthIn(max = ReadingColumn).fillMaxWidth().verticalScroll(rememberScrollState()).padding(12.dp)) {
                    Trouble(shown.trouble, shown.computer, actions.again)
                }
            }
        }
    }
}

@Composable
private fun Bar(shown: PageShown, actions: PageActions) {
    val where = shortAddress(shown.address)
    Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(4.dp), verticalAlignment = Alignment.CenterVertically) {
        IconAct(Icons.Close, text(R.string.close), actions.close)
        Column(Modifier.weight(1f).padding(horizontal = 4.dp)) {
            val name = shown.title ?: where
            Text(name, Modifier.semantics { heading() }, style = Type.title, maxLines = if (largeText) 2 else 1, overflow = TextOverflow.Ellipsis)
            // Where one is stands there always: the page writes its own title.
            if (name != where) Text(where, color = Coy.colors.muted, style = Type.code, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (shown.trouble == null) IconAct(Icons.Again, text(R.string.page_reload), actions.reload)
    }
}

@Composable
private fun Trouble(why: PageTrouble, computer: String, onAgain: () -> Unit) = when (why) {
    PageTrouble.OldComputer -> Notice(text(R.string.computer_must_update, computer), text(R.string.page_old))
    PageTrouble.OldView -> Notice(text(R.string.page_view_old), null)
    PageTrouble.Own -> Notice(text(R.string.page_own), null)
    PageTrouble.Nobody -> Notice(text(R.string.page_nobody), null, button = text(R.string.try_again), onClick = onAgain)
    PageTrouble.Away -> Notice(text(R.string.not_connected), null, button = text(R.string.try_again), onClick = onAgain)
    PageTrouble.Failed -> Notice(text(R.string.page_failed), null, button = text(R.string.try_again), onClick = onAgain)
}
