package dev.dkk115.coy.ui.conversation

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.ModelGroup
import dev.dkk115.coy.model.NoWay
import dev.dkk115.coy.model.WayOn
import dev.dkk115.coy.model.WaysOn
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Choices
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.GroupName
import dev.dkk115.coy.ui.parts.IconAct
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Line
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.largeText
import dev.dkk115.coy.ui.parts.rememberNow
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.dayAndTime
import dev.dkk115.coy.words.goesOn
import dev.dkk115.coy.words.text

// How a conversation goes on that a limit or an error has stopped: the buttons under the words that say why, the models to go on in, and the
// line over the field while the computer waits for the limit. Which ways there are is decided in Rust, for the desktop too (`ways_on.rs`).

/** The models that a stopped conversation can go on in, as far as they are known. */
sealed interface ModelsToGoOn {
    data object Reading : ModelsToGoOn

    data object Failed : ModelsToGoOn

    data class Known(val all: List<ModelGroup>) : ModelsToGoOn
}

/** What has become of the ways on that the person has chosen. */
@Immutable
data class WaysAsked(
    /** The turn for which one is on its way or has gone. The computer takes each once. */
    val pressed: String? = null,
    /** The turn for which the last one did not go, and why. */
    val refused: Pair<String, NoWay>? = null,
    /** The computer is being told not to go on by itself. */
    val cancelling: Boolean = false,
    /** It did not take that. */
    val notCancelled: Boolean = false,
    val models: ModelsToGoOn = ModelsToGoOn.Reading,
)

@Immutable
data class WaysActions(
    /** The turn is to go on, in any way but in another model. */
    val take: (String, WayOn) -> Unit = { _, _ -> },
    /** Somebody wants to choose a model: the computer is asked for them. */
    val models: () -> Unit = {},
    /** The turn is to go on in this model of this provider. */
    val goOnIn: (turn: String, provider: String, model: String) -> Unit = { _, _, _ -> },
    /** The computer is not to go on by itself. */
    val stopWaiting: () -> Unit = {},
)

private val WayOn.words: Int
    get() =
        when (this) {
            WayOn.OtherModel -> R.string.go_on_other
            is WayOn.WhenReset -> R.string.go_on_reset
            WayOn.Now -> R.string.go_on
            WayOn.Again -> R.string.go_on_again
        }

private val NoWay.words: Int
    get() =
        when (this) {
            NoWay.NothingWent -> R.string.no_way_nothing
            NoWay.NotPlanned -> R.string.no_way_planned
            NoWay.Model -> R.string.no_way_model
        }

/** What the times that are told here count in. */
internal const val MINUTES_MS = 20_000L

/** The ways on, as buttons under the words that say why the conversation has stopped. [there]: the computer is, and can be told. */
@Composable
internal fun Ways(on: WaysOn, asked: WaysAsked, there: Boolean, onTake: (WayOn) -> Unit, modifier: Modifier = Modifier) {
    val resources = LocalResources.current
    val now = rememberNow(MINUTES_MS)
    Column(modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
        Choices(ranked = false) {
            on.ways.forEach { way ->
                val time = (way as? WayOn.WhenReset)?.let { resources.dayAndTime(it.at, now) }
                // One of them at most goes on with a single press, and stands out.
                val look = if (way == WayOn.OtherModel) Look.Plain else Look.Tinted
                Act(text(way.words), { onTake(way) }, look = look, enabled = there && asked.pressed != on.turn, beside = time)
            }
        }
        asked.refused?.takeIf { (turn) -> turn == on.turn }?.let { (_, why) ->
            Text(text(why.words), Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = Coy.colors.danger, style = Type.body.breaking)
        }
    }
}

/**
 * That the computer goes on by itself, when, and the button that it shall not. It stands where the strip of the steps does and is as high.
 * [enabled]: the computer can be told now.
 */
@Composable
internal fun WaitLine(at: Long, asked: WaysAsked, there: Boolean, typing: Boolean, onCancel: () -> Unit, modifier: Modifier = Modifier) {
    val colors = Coy.colors
    val resources = LocalResources.current
    val now = rememberNow(MINUTES_MS)
    val enabled = there && !asked.cancelling
    val words = resources.goesOn(at, now)
    // In the one line that a large text has while the person types, the time is what matters.
    val short = typing && largeText
    Row(
        modifier.fillMaxWidth().heightIn(min = TouchSize).padding(start = 10.dp),
        Arrangement.spacedBy(8.dp),
        Alignment.CenterVertically,
    ) {
        Glyph(Icons.Clock, size = 16.dp, tint = colors.muted)
        Column(Modifier.weight(1f)) {
            // Two lines have room beside the button at the usual size of the text.
            Text(
                if (short) resources.dayAndTime(at, now) else words,
                Modifier.semantics { if (short) contentDescription = words },
                color = colors.muted,
                style = Type.body.breaking,
                maxLines = if (short) 1 else 2,
                overflow = TextOverflow.Ellipsis,
            )
            if (asked.notCancelled) {
                Text(
                    text(R.string.wait_not_cancelled),
                    Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                    color = colors.danger,
                    style = Type.meta.breaking,
                )
            }
        }
        // Beside a large text there is no room for the word.
        if (largeText) {
            IconAct(Icons.Close, text(R.string.cancel), onCancel, enabled = enabled, tint = colors.muted)
        } else {
            Act(text(R.string.cancel), onCancel, look = Look.Bare, enabled = enabled)
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ModelsSheet(models: ModelsToGoOn, onPick: (provider: String, model: String) -> Unit, onAgain: () -> Unit, onClose: () -> Unit) {
    val colors = Coy.colors
    ModalBottomSheet(
        onDismissRequest = onClose,
        sheetState = rememberBottomSheetState(SheetValue.Hidden, enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded)),
        containerColor = if (colors.dark) colors.band else colors.base,
        scrimColor = colors.scrim,
        dragHandle = null,
    ) { ModelsDetail(models, onPick, onAgain) }
}

/** The models by their providers, in the order of the desktop's list. A tap goes on in one at once. */
@Composable
internal fun ModelsDetail(models: ModelsToGoOn, onPick: (provider: String, model: String) -> Unit, onAgain: () -> Unit, modifier: Modifier = Modifier) {
    val colors = Coy.colors
    Column(modifier.fillMaxWidth()) {
        Text(
            text(R.string.go_on_other),
            Modifier.padding(start = Edge, end = Edge, top = 18.dp, bottom = 4.dp).semantics { heading() },
            style = Type.title.breaking,
        )
        val note = Modifier.padding(horizontal = Edge, vertical = 16.dp)
        when (models) {
            ModelsToGoOn.Reading -> {
                Row(note, Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                    WorkingMark(color = colors.muted)
                    Text(text(R.string.loading), color = colors.muted, style = Type.body)
                }
            }

            ModelsToGoOn.Failed -> {
                Column(note, Arrangement.spacedBy(10.dp)) {
                    Text(text(R.string.models_failed), color = colors.muted, style = Type.body.breaking)
                    Act(text(R.string.try_again), onAgain)
                }
            }

            is ModelsToGoOn.Known -> {
                if (models.all.isEmpty()) Text(text(R.string.models_none), note, color = colors.muted, style = Type.body.breaking)
                LazyColumn(Modifier.fillMaxWidth(), contentPadding = PaddingValues(bottom = 16.dp)) {
                    models.all.forEach { group ->
                        item("provider/${group.provider}") { GroupName(group.name) }
                        items(group.models, key = { "model/${group.provider}/${it.id}" }) { model ->
                            Line(model.name, Modifier.padding(horizontal = Edge - 14.dp), leads = false) { onPick(group.provider, model.id) }
                        }
                    }
                }
            }
        }
    }
}
