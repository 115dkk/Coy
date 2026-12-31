package dev.dkk115.coy.ui.conversation

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.GoingBack
import dev.dkk115.coy.model.Named
import dev.dkk115.coy.model.PendingUndo
import dev.dkk115.coy.model.Told
import dev.dkk115.coy.model.WayBack
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Card
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Facts
import dev.dkk115.coy.ui.parts.IconAct
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.NOT_NOW
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.facts
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text

// Going back to a message of one's own, and going on from it or from an answer in a new conversation. The rules and the words are the desktop's (`rewind.rs`).

/** What is under way with the messages of a conversation. */
@Immutable
data class ReturnAsked(
    /** Whose question is open. */
    val message: String? = null,
    /** Null while the computer looks what would go. */
    val question: GoingBack? = null,
    /** The computer goes back, or finishes an undo. */
    val going: Boolean = false,
    /** The row from which a new conversation is being made: a message, or the end of a turn. */
    val branching: String? = null,
    /** What there is to say of the last one. */
    val told: Told? = null,
    /** The names of files that came back and have to be attached again. */
    val without: List<String> = emptyList(),
) {
    /** Nothing is under way that another one would have to wait for. */
    val rests: Boolean get() = branching == null && !going
}

@Immutable
data class ReturnActions(
    val ask: (message: String) -> Unit = {},
    val branch: (row: String) -> Unit = {},
    val go: (WayBack) -> Unit = {},
    val close: () -> Unit = {},
    /** Goes on with an undo that waits, or gives it up. */
    val settle: (PendingUndo, goOn: Boolean) -> Unit = { _, _ -> },
    /** What was told is read. */
    val read: () -> Unit = {},
)

/** What can be done with a message, below it once it is touched. [free]: the computer is there and no turn is at work. */
@Composable
internal fun MessageActs(message: String, words: String, returns: Boolean, free: Boolean, asked: ReturnAsked, actions: ReturnActions) {
    FlowRow(horizontalArrangement = Arrangement.spacedBy(4.dp, Alignment.End), verticalArrangement = Arrangement.Center) {
        if (words.isNotEmpty()) CopyAct(text(R.string.copy_message)) { words }
        if (!returns) return@FlowRow
        val can = free && asked.rests
        Act(text(R.string.edit_message), { actions.ask(message) }, look = Look.Bare, icon = Icons.Pen, enabled = can)
        Act(text(R.string.branch_message), { actions.branch(message) }, look = Look.Bare, icon = Icons.Branch, enabled = can)
        if (asked.branching == message) WorkingMark(size = 16.dp, color = Coy.colors.muted)
    }
}

/** Goes on from the answer of the turn that the row [end] ends, beside the copy of it. [free]: as for [MessageActs]. */
@Composable
internal fun BranchAct(end: String, free: Boolean, asked: ReturnAsked, actions: ReturnActions) {
    val muted = Coy.colors.muted
    if (asked.branching == end) {
        Box(Modifier.size(TouchSize), Alignment.Center) { WorkingMark(size = 16.dp, color = muted) }
    } else {
        val can = free && asked.rests
        val seen = Modifier.alpha(if (can) 1f else NOT_NOW)
        IconAct(Icons.Branch, text(R.string.branch_message), { actions.branch(end) }, seen, enabled = can, tint = muted, iconSize = 18.dp)
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ReturnSheet(asked: ReturnAsked, actions: ReturnActions) {
    val colors = Coy.colors
    ModalBottomSheet(
        onDismissRequest = actions.close,
        sheetState = rememberBottomSheetState(SheetValue.Hidden, enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded)),
        containerColor = if (colors.dark) colors.band else colors.base,
        scrimColor = colors.scrim,
        dragHandle = null,
    ) { ReturnDetail(asked, actions) }
}

@Composable
internal fun ReturnDetail(asked: ReturnAsked, actions: ReturnActions) {
    Column(
        Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Edge).padding(top = 18.dp, bottom = 20.dp),
        Arrangement.spacedBy(14.dp),
    ) {
        Text(text(R.string.edit_message), Modifier.semantics { heading() }, style = Type.title)
        when (val question = asked.question) {
            null -> {
                Under(text(R.string.undo_checking))
            }

            is GoingBack.Refused -> {
                ToldText(question.told)
                Act(text(R.string.close), actions.close, Modifier.fillMaxWidth())
            }

            is GoingBack.Ask -> {
                Listed(text(R.string.undo_files), question.files)
                Listed(null, question.ends)
                for (note in question.notes) Text(text(note), color = Coy.colors.muted, style = Type.body.breaking)
                if (asked.going) {
                    Under(text(R.string.undoing))
                } else {
                    Ways(question.ways, actions)
                }
            }
        }
    }
}

/** One below the other: which of them is meant has to be read, and they are long. */
@Composable
private fun ColumnScope.Ways(ways: List<WayBack>, actions: ReturnActions) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        for (way in ways) Act(text(way.label), { actions.go(way) }, Modifier.fillMaxWidth(), if (ways.size == 1) Look.Tinted else Look.Plain)
        Act(text(R.string.cancel), actions.close, Modifier.fillMaxWidth(), Look.Bare)
    }
}

@Composable
private fun Under(words: String) {
    Row(Modifier.padding(vertical = 8.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        WorkingMark(color = Coy.colors.muted)
        Text(words, color = Coy.colors.muted, style = Type.body)
    }
}

/** More than so many are counted: the question and its buttons have to stay in reach. */
private const val NAMED = 12

@Composable
private fun Listed(title: String?, items: List<Named>) {
    if (items.isEmpty()) return
    val colors = Coy.colors
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        if (title != null) Text(title, color = colors.muted, style = Type.label)
        for (item in items.take(NAMED)) Facts(facts(text(item.name), item.tag?.let { text(it) }), style = Type.body)
        if (items.size > NAMED) Text(text(R.string.files_left_out, items.size - NAMED), color = colors.muted, style = Type.body)
    }
}

@Composable
private fun ToldText(told: Told) {
    Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
        Text(listOfNotNull(told.line, told.why).map { text(it) }.joinToString(": "), style = Type.body.breaking)
        for (item in told.about) Facts(facts(text(item.name), item.tag?.let { text(it) }), color = Coy.colors.muted, style = Type.meta)
    }
}

/** Whether there is something to say of an undo: one that waits for the person, or the last one. */
internal fun returnsTell(undo: PendingUndo?, asked: ReturnAsked): Boolean =
    undo?.told != null || asked.told != null || asked.without.isNotEmpty() || undo?.waits == true

/** Over the field: an undo that waits for the person, or what there is to say of the last one. */
@Composable
internal fun ReturnCard(undo: PendingUndo?, asked: ReturnAsked, there: Boolean, actions: ReturnActions, modifier: Modifier = Modifier) {
    if (!returnsTell(undo, asked)) return
    val told = undo?.told ?: asked.told
    Card(modifier.semantics { liveRegion = LiveRegionMode.Polite }) {
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            told?.let { ToldText(it) }
            if (asked.without.isNotEmpty()) {
                Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
                    Text(text(R.string.files_not_back), style = Type.body.breaking)
                    for (name in asked.without) Text(name, color = Coy.colors.muted, style = Type.meta)
                }
            }
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (undo?.waits == true) {
                    val can = there && !asked.going
                    Act(text(R.string.try_again), { actions.settle(undo, true) }, look = Look.Tinted, enabled = can)
                    Act(text(R.string.undo_give_up), { actions.settle(undo, false) }, enabled = can)
                } else {
                    Act(text(R.string.close), actions.read)
                }
            }
        }
    }
}
