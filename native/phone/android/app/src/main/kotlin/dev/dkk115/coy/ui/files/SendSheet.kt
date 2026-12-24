package dev.dkk115.coy.ui.files

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.Session
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.folderName
import dev.dkk115.coy.ui.conversation.Field
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.BesideLine
import dev.dkk115.coy.ui.parts.Chip
import dev.dkk115.coy.ui.parts.Choice
import dev.dkk115.coy.ui.parts.Choosing
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.IconAct
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.LinkLine
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.largeText
import dev.dkk115.coy.ui.parts.withoutDisguise
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.CoreText
import dev.dkk115.coy.words.bytes
import dev.dkk115.coy.words.counted
import dev.dkk115.coy.words.text

/** What another app shares, and where it is to go. */
@Immutable
data class Share(
    /** How many files; 0 when it is a text alone. */
    val count: Int,
    /** Of a single file; null until the other app has said it. */
    val name: String?,
    /** Of all of them; null until it is known. */
    val size: Long?,
    val computers: List<Computer>,
    val computer: Computer,
    /** The conversation that it goes into; null for the computer's downloads. */
    val talk: Session?,
    /** It goes over mobile data. */
    val metered: Boolean = false,
)

@Immutable
data class ShareActions(
    val computer: (String) -> Unit = {},
    /** Null: the downloads. */
    val talk: (SessionRef?) -> Unit = {},
    val send: () -> Unit = {},
    val close: () -> Unit = {},
)

private enum class Page { Share, Talk, Computer }

/** The small sheet over the app that something is shared from. Most of the time it is right as it stands, and one tap sends it. */
@Composable
fun SendSheet(words: TextFieldState, share: Share, actions: ShareActions, modifier: Modifier = Modifier, first: Int = 0) {
    var page by rememberSaveable { mutableStateOf(Page.entries[first]) }
    val back = { page = Page.Share }
    if (page != Page.Share) BackHandler(onBack = back)
    Column(modifier) {
        when (page) {
            Page.Share -> {
                Sharing(words, share, actions) { page = it }
            }

            Page.Talk -> {
                Choosing(text(R.string.share_where), back) {
                    if (share.count > 0) {
                        item("downloads") {
                            Choice(Icons.Download, text(R.string.share_downloads), null, share.talk == null) {
                                actions.talk(null)
                                back()
                            }
                        }
                    }
                    items(share.computer.sessions, key = { it.ref.session }) { session ->
                        Choice(Icons.Talk, session.name(), null, share.talk?.ref == session.ref, under = { Folder(session) }) {
                            actions.talk(session.ref)
                            back()
                        }
                    }
                }
            }

            Page.Computer -> {
                Choosing(text(R.string.share_computer), back) {
                    items(share.computers.filter { it.link !is Link.Ended }, key = { it.id }) { computer ->
                        Choice(Icons.Computer, computer.name, null, computer.id == share.computer.id, under = { LinkLine(computer) }) {
                            actions.computer(computer.id)
                            back()
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun Folder(session: Session) {
    session.folder?.let { Text(folderName(it), color = Coy.colors.muted, style = Type.meta, maxLines = 1, overflow = TextOverflow.Ellipsis) }
}

@Composable
private fun Session.name(): String = title.ifEmpty { text(R.string.new_task) }.lineSequence().first()

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Sharing(words: TextFieldState, share: Share, actions: ShareActions, onPage: (Page) -> Unit) {
    val colors = Coy.colors
    val resources = LocalResources.current
    val sends = if (share.count == 0) share.talk != null && words.text.isNotBlank() else true
    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(bottom = 12.dp)) {
        Row(Modifier.fillMaxWidth().padding(start = Edge, end = 6.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(text(R.string.share_title), Modifier.weight(1f).semantics { heading() }, style = Type.title)
            IconAct(Icons.Close, text(R.string.close), actions.close, tint = colors.muted)
        }
        if (share.count > 0) {
            Row(Modifier.fillMaxWidth().padding(horizontal = Edge, vertical = 4.dp), Arrangement.spacedBy(10.dp)) {
                BesideLine(Type.body) { Glyph(Icons.File, tint = colors.muted) }
                Column(Modifier.weight(1f)) {
                    val what =
                        if (share.count ==
                            1
                        ) {
                            share.name?.let(::withoutDisguise) ?: counted(R.plurals.files, 1)
                        } else {
                            counted(R.plurals.files, share.count)
                        }
                    Text(what, style = Type.body, maxLines = 2, overflow = TextOverflow.MiddleEllipsis)
                    val about = listOfNotNull(share.size?.let(resources::bytes), text(R.string.share_metered).takeIf { share.metered })
                    if (about.isNotEmpty()) Text(about.joinToString(CoreText.AND), color = colors.muted, style = Type.meta.breaking)
                }
            }
        }
        // Into the downloads goes a file alone: there is nobody who would read a word beside it.
        if (share.talk != null || share.count == 0) {
            val hint = text(if (share.count == 0) R.string.message_hint else R.string.share_words)
            Field(
                words,
                hint,
                Modifier.fillMaxWidth().padding(horizontal = Edge, vertical = 10.dp),
                lines =
                    if (share.count ==
                        0
                    ) {
                        3
                    } else {
                        2
                    },
                onSend = { if (sends) actions.send() },
            )
        }
        if (!share.computer.there) LinkLine(share.computer, Modifier.padding(horizontal = Edge, vertical = 6.dp))
        val chips =
            @Composable { place: Modifier ->
                FlowRow(place, Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) {
                    val where = share.talk?.name() ?: text(if (share.count > 0) R.string.share_downloads else R.string.share_pick)
                    Chip(if (share.talk != null) Icons.Talk else Icons.Download, where, text(R.string.share_where)) { onPage(Page.Talk) }
                    if (share.computers.size > 1) Chip(Icons.Computer, share.computer.name, text(R.string.share_computer)) { onPage(Page.Computer) }
                }
            }
        val send = @Composable { place: Modifier -> Act(text(R.string.send), actions.send, place, Look.Filled, enabled = sends) }
        val around = Modifier.fillMaxWidth().padding(start = 14.dp, end = 14.dp, top = 8.dp)
        if (largeText) {
            Column(around, Arrangement.spacedBy(10.dp)) {
                chips(Modifier)
                send(Modifier.fillMaxWidth())
            }
        } else {
            Row(around, Arrangement.spacedBy(8.dp), Alignment.Bottom) {
                chips(Modifier.weight(1f))
                send(Modifier)
            }
        }
    }
}

/** What stands on the sheet of someone who has no computer yet. */
@Composable
fun SendNowhere(onOpen: () -> Unit, onClose: () -> Unit) {
    Column(Modifier.fillMaxWidth().padding(bottom = 14.dp)) {
        Row(Modifier.fillMaxWidth().padding(start = Edge, end = 6.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(text(R.string.share_title), Modifier.weight(1f).semantics { heading() }, style = Type.title)
            IconAct(Icons.Close, text(R.string.close), onClose, tint = Coy.colors.muted)
        }
        Text(text(R.string.share_nowhere), Modifier.padding(horizontal = Edge, vertical = 6.dp), style = Type.body.breaking)
        Act(text(R.string.connect_computer), onOpen, Modifier.fillMaxWidth().padding(horizontal = 14.dp).padding(top = 10.dp), Look.Filled)
    }
}
