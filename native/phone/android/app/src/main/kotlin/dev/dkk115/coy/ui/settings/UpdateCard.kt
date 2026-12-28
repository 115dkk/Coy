package dev.dkk115.coy.ui.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.markdown.MarkdownText
import dev.dkk115.coy.ui.conversation.BlockView
import dev.dkk115.coy.ui.files.Bar
import dev.dkk115.coy.ui.files.part
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Card
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Facts
import dev.dkk115.coy.ui.parts.Group
import dev.dkk115.coy.ui.parts.Line
import dev.dkk115.coy.ui.parts.Lines
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.SwitchLine
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.facts
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.update.News
import dev.dkk115.coy.update.Offer
import dev.dkk115.coy.update.Trouble
import dev.dkk115.coy.update.Unknown
import dev.dkk115.coy.update.Update
import dev.dkk115.coy.words.amount
import dev.dkk115.coy.words.bytes
import dev.dkk115.coy.words.text

/** How it stands with a newer version of the app. */
@Immutable
data class Updating(
    val state: Update,
    /** When GitHub was asked last, in words. */
    val asked: String? = null,
    /** Coy looks for new versions by itself. */
    val looks: Boolean = true,
    /** The phone is on mobile data. */
    val metered: Boolean = false,
)

data class UpdateActions(
    val ask: () -> Unit = {},
    /** Downloads the version and installs it. */
    val take: () -> Unit = {},
    val stop: () -> Unit = {},
    /** Opens the phone's settings where Coy is allowed to install. */
    val leave: () -> Unit = {},
    val looks: (Boolean) -> Unit = {},
    /** Opens the page of a version in the browser. */
    val page: (Offer) -> Unit = {},
)

/** The version that waits, as long as there is one. */
val Update.offer: Offer?
    get() =
        when (this) {
            is Update.Found -> offer
            is Update.Fetching -> offer
            is Update.NeedsLeave -> offer
            is Update.Ready -> offer
            is Update.Installing -> offer
            Update.Unasked, Update.Asking, Update.Newest, is Update.Unread -> null
        }

/** All there is to say and to do about versions, on the page that tells which one this is. */
@Composable
internal fun UpdateGroup(updating: Updating, actions: UpdateActions) {
    Group(text(R.string.updates)) {
        UpdateCard(updating, actions)
        val state = updating.state
        val rows = ArrayList<@Composable () -> Unit>()
        if (state.offer == null) {
            val words =
                when (state) {
                    Update.Asking -> R.string.update_asking
                    Update.Newest -> R.string.update_newest
                    is Update.Unread -> state.why.words
                    else -> R.string.update_unasked
                }
            val asked = updating.asked?.takeIf { state == Update.Newest }?.let { text(R.string.update_asked_at, it) }
            rows +=
                { Line(text(R.string.update_check), under = text(words), more = asked, leads = false, busy = state == Update.Asking, onClick = actions.ask) }
        }
        rows += { SwitchLine(text(R.string.update_looks), text(R.string.update_looks_how), updating.looks, actions.looks) }
        Lines(*rows.toTypedArray())
    }
}

private val Unknown.words
    get() =
        when (this) {
            Unknown.Offline -> R.string.update_offline
            Unknown.Limited -> R.string.update_limited
            Unknown.Unreadable -> R.string.update_unreadable
        }

/** The newer version, how far it is, and the one press that takes it. Nothing while there is none. */
@Composable
internal fun UpdateCard(updating: Updating, actions: UpdateActions) {
    val state = updating.state
    val offer = state.offer ?: return
    val resources = LocalResources.current
    var news by remember { mutableStateOf(false) }
    if (news) NewsSheet(offer.news) { news = false }
    Card(Modifier.semantics { liveRegion = LiveRegionMode.Polite }) {
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(text(R.string.update_version, offer.version), style = Type.entry.breaking)
                val mobile = text(R.string.update_mobile).takeIf { updating.metered && state !is Update.Ready && state !is Update.Installing }
                val size = if (state is Update.Fetching) resources.amount(state.come, offer.size) else resources.bytes(offer.size)
                Facts(facts(size, mobile), color = Coy.colors.muted, style = Type.body.breaking)
            }
            when (state) {
                is Update.Fetching -> {
                    Bar(part(state.come, offer.size))
                }

                is Update.Installing -> {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                        WorkingMark(size = 15.dp, color = Coy.colors.muted)
                        Text(text(R.string.update_installing_how), color = Coy.colors.muted, style = Type.body.breaking)
                    }
                }

                is Update.NeedsLeave -> {
                    Text(text(R.string.update_leave), style = Type.body.breaking)
                }

                is Update.Found -> {
                    state.trouble?.let { Text(text(it.words), color = Coy.colors.warning, style = Type.body.breaking) }
                }

                else -> {}
            }
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Next(state, offer, actions)
                if (offer.news.any { it.changes.isNotBlank() }) Act(text(R.string.update_news), { news = true }, look = Look.Bare)
            }
        }
    }
}

/** What the person can do now. */
@Composable
private fun Next(state: Update, offer: Offer, actions: UpdateActions) {
    when (state) {
        is Update.Fetching -> {
            Act(text(R.string.stop), actions.stop)
        }

        is Update.NeedsLeave -> {
            Act(text(R.string.phone_settings), actions.leave, look = Look.Tinted)
            Act(text(R.string.cancel), actions.stop)
        }

        is Update.Ready -> {
            Act(text(R.string.file_install), actions.take, look = Look.Tinted)
        }

        is Update.Found -> {
            val trouble = state.trouble
            // Another try ends as this one did.
            val hopeless = trouble == Trouble.OtherKey || trouble == Trouble.Incompatible
            if (!hopeless) Act(text(if (trouble == null) R.string.update_now else R.string.try_again), actions.take, look = Look.Tinted)
            if (hopeless || trouble == Trouble.Refused) Act(text(R.string.update_page), { actions.page(offer) })
        }

        else -> {}
    }
}

private val Trouble.words
    get() =
        when (this) {
            Trouble.Offline -> R.string.update_broke_off
            Trouble.Damaged -> R.string.update_damaged
            Trouble.NoRoom -> R.string.file_no_space_here
            Trouble.OtherKey -> R.string.update_other_key
            Trouble.Incompatible -> R.string.update_incompatible
            Trouble.Refused -> R.string.update_refused
        }

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun NewsSheet(news: List<News>, onClose: () -> Unit) {
    val colors = Coy.colors
    ModalBottomSheet(
        onDismissRequest = onClose,
        sheetState = rememberBottomSheetState(SheetValue.Hidden, enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded)),
        containerColor = if (colors.dark) colors.band else colors.base,
        scrimColor = colors.scrim,
        dragHandle = null,
    ) { NewsDetail(news, onClose) }
}

/** What the versions since this one brought, the newest first, as their releases tell it. */
@Composable
internal fun NewsDetail(news: List<News>, onClose: () -> Unit) {
    Column(
        Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Edge).padding(top = 18.dp, bottom = 20.dp),
        Arrangement.spacedBy(14.dp),
    ) {
        Text(text(R.string.update_news), Modifier.semantics { heading() }, style = Type.title)
        for (one in news.filter { it.changes.isNotBlank() }) {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(one.version, color = Coy.colors.muted, style = Type.label)
                for (block in remember(one) { MarkdownText().read(one.changes) }) BlockView(block, style = Type.body)
            }
        }
        Act(text(R.string.close), onClose, Modifier.fillMaxWidth())
    }
}
