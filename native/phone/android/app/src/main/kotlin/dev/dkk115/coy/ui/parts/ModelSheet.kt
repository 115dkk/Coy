package dev.dkk115.coy.ui.parts

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.ModelChoice
import dev.dkk115.coy.model.ModelGroup
import dev.dkk115.coy.model.ModelName
import dev.dkk115.coy.model.ModelsRead
import dev.dkk115.coy.model.find
import dev.dkk115.coy.ui.settings.Framed
import dev.dkk115.coy.ui.settings.effortName
import dev.dkk115.coy.ui.settings.nameOf
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text
import dev.dkk115.coy.words.title

// The model that a task begins on or a conversation goes on with: which one it is, beside the field, and the sheet in which it is chosen.

/** What can be chosen, and what holds now. */
@Immutable
data class ModelField(
    val models: ModelsRead = ModelsRead.Reading,
    /** The model of the person's choice. Null for a new task where that is left to the computer. */
    val chosen: ModelChoice? = null,
    /** The one that the computer takes by itself for a new task. Null in a conversation, which has a model. */
    val usual: ModelChoice? = null,
    /** The computer is being told of the choice. */
    val going: Boolean = false,
    /** It did not take it. */
    val refused: Boolean = false,
    /** Whether ultracode is on; null where it cannot be had, or where nobody knows. */
    val ultracode: Boolean? = null,
    /** What the choice is called that leaves the model to Coy, where that is not the default of new tasks. No effort is asked for then. */
    val byCoy: String? = null,
    /** What there is to know of that choice and the others, above them. */
    val about: List<String> = emptyList(),
) {
    val holds: ModelChoice? get() = chosen ?: usual
}

@Immutable
data class ModelActions(
    /** Somebody wants to choose: the models are read, and what was refused before is forgotten. */
    val look: () -> Unit = {},
    /** Null leaves it to the computer. The second is called once it holds. */
    val pick: (ModelChoice?, () -> Unit) -> Unit = { _, done -> done() },
    val ultracode: (Boolean) -> Unit = {},
)

/** Which model it is and how much it is to think. Until the names are known it says only what is chosen here. */
@Composable
internal fun ModelChip(field: ModelField, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val holds = field.holds
    val known = (field.models as? ModelsRead.Known)?.all
    val name = if (holds == null || known == null) text(R.string.model) else known.nameOf(holds)
    SmallChip(Icons.Model, name, text(R.string.model_choice), modifier, holds?.effort?.let(::effortName), onClick)
}

/** Says that ultracode is on, by its mark alone when [short]. While it is off nothing stands there: the switch is on the sheet, which both lead to. */
@Composable
internal fun UltracodeChip(field: ModelField, short: Boolean, onClick: () -> Unit) {
    if (field.ultracode != true) return
    val name = text(R.string.ultracode)
    val mark = @Composable { Glyph(Icons.Agents, size = 16.dp, tint = Coy.colors.accent) }
    SmallChip(name, text(R.string.model_choice), Modifier, mark, onClick, choice = false, short = short)
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ModelSheet(field: ModelField, actions: ModelActions, onClose: () -> Unit) {
    val colors = Coy.colors
    LaunchedEffect(Unit) { actions.look() }
    ModalBottomSheet(
        onDismissRequest = onClose,
        sheetState = rememberBottomSheetState(SheetValue.Hidden, enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded)),
        containerColor = if (colors.dark) colors.band else colors.base,
        scrimColor = colors.scrim,
        dragHandle = null,
    ) { ModelPages(field, { if (!field.going) actions.pick(it, onClose) }, actions.look, actions.ultracode) }
}

/** How far a line stands from the list's edge, so that its words begin where the title does. */
private val InList = 12.dp

private val Rounded = Modifier.clip(RoundedCornerShape(12.dp))

/** With more models than this nobody looks for one by scrolling. */
private const val FEW = 12

/**
 * First the provider, then its model, and then how much that is to think, where it can be told. It opens at the provider in use: another of
 * its models, or another effort, is what is wanted most. Where the choice can be Coy's it opens before the providers, for that comes first.
 */
@Composable
internal fun ModelPages(field: ModelField, onPick: (ModelChoice?) -> Unit, onAgain: () -> Unit, onUltracode: (Boolean) -> Unit = {}) {
    val all = (field.models as? ModelsRead.Known)?.all
    if (all.isNullOrEmpty()) {
        Choosing(text(R.string.model)) {
            if (field.byCoy != null) told(field)
            byCoy(field, onPick)
            item("none") { Instead(field.models, onAgain) }
        }
        return
    }
    val holds = field.holds
    // Empty: the page of the providers, which the person has gone back to.
    var provider by rememberSaveable { mutableStateOf<String?>(null) }
    var model by rememberSaveable { mutableStateOf<String?>(null) }
    val first =
        remember(all, field.byCoy == null) {
            if (field.byCoy != null) null else all.find { it.provider == holds?.provider }?.provider ?: all.singleOrNull()?.provider
        }
    val group = all.find { it.provider == (provider ?: first) }
    val one = group?.models?.find { it.id == model }
    when {
        group == null -> {
            Providers(all, field, onPick, onUltracode) { provider = it }
        }

        one == null -> {
            val back = { provider = "" }
            ModelsOf(group, field, back.takeIf { all.size > 1 || field.usual != null || field.byCoy != null }, onUltracode) {
                if (it.efforts.isEmpty() || field.byCoy != null) onPick(ModelChoice(group.provider, it.id)) else model = it.id
            }
        }

        else -> {
            Efforts(group, one, field, { model = null }, onPick)
        }
    }
}

@Composable
private fun Providers(all: List<ModelGroup>, field: ModelField, onPick: (ModelChoice?) -> Unit, onUltracode: (Boolean) -> Unit, onProvider: (String) -> Unit) {
    Choosing(text(if (field.byCoy == null) R.string.providers else R.string.model)) {
        told(field)
        ultracode(field, onUltracode)
        byCoy(field, onPick)
        field.usual?.let { usual ->
            item("usual") { Option(text(R.string.model_usual), all.nameOf(usual), field.chosen == null, Rounded, InList) { onPick(null) } }
        }
        items(all, key = { "provider/${it.provider}" }) { group ->
            val holds = field.chosen?.takeIf { it.provider == group.provider }
            Option(group.title(), holds?.let { all.nameOf(it) }, holds != null, Rounded, InList) { onProvider(group.provider) }
        }
    }
}

@Composable
private fun ModelsOf(group: ModelGroup, field: ModelField, onBack: (() -> Unit)?, onUltracode: (Boolean) -> Unit, onModel: (ModelName) -> Unit) {
    val query = rememberTextFieldState()
    val many = group.models.size > FEW
    val asked = query.text.trim().toString()
    val found = group.models.filter { one -> listOf(one.name, one.id).any { it.contains(asked, ignoreCase = true) } }
    val holds = field.holds?.takeIf { it.provider == group.provider }
    val list = rememberLazyListState(remember(group.provider) { (group.models.indexOfFirst { it.id == holds?.model } - 1).coerceAtLeast(0) })
    // As high as it can be while somebody searches in it: the field would run away from under the finger.
    Choosing(
        group.title(),
        onBack,
        if (many) Modifier.fillMaxHeight().imePadding() else Modifier,
        list,
        above = {
            if (many) {
                Framed(
                    query,
                    text(R.string.search_models),
                    text(R.string.search_models),
                    code = false,
                    Modifier.padding(horizontal = Edge, vertical = 6.dp),
                )
            }
        },
    ) {
        told(field)
        if (asked.isEmpty()) ultracode(field, onUltracode)
        if (found.isEmpty()) item("nothing") { Note(text(R.string.nothing_to_show)) }
        items(found, key = { "model/${it.id}" }) { one ->
            val here = holds?.takeIf { it.model == one.id }
            Option(one.name, one.about(here?.effort), here != null, Rounded, InList) { onModel(one) }
        }
    }
}

/** What stands under its name in a list: the program that the account has for it, and how much it is to think where it is the one in use. */
internal fun ModelName.about(effort: String?): String? = listOfNotNull(mark, effort?.let(::effortName)).joinToString(" · ").ifEmpty { null }

@Composable
private fun Efforts(group: ModelGroup, model: ModelName, field: ModelField, onBack: () -> Unit, onPick: (ModelChoice) -> Unit) {
    val holds = field.holds?.takeIf { it.provider == group.provider && it.model == model.id }
    Choosing(model.name, onBack) {
        told(field)
        item("name") { Text(text(R.string.effort), Modifier.padding(horizontal = InList, vertical = 6.dp), color = Coy.colors.muted, style = Type.label) }
        item("usual") {
            Option(text(R.string.default_value), null, holds != null && holds.effort == null, Rounded, InList) { onPick(ModelChoice(group.provider, model.id)) }
        }
        items(model.efforts, key = { "effort/$it" }) { effort ->
            Option(effortName(effort), null, holds?.effort == effort, Rounded, InList) { onPick(ModelChoice(group.provider, model.id, effort)) }
        }
    }
}

/** It holds for whichever model is chosen, and so it stands before them. */
private fun LazyListScope.ultracode(field: ModelField, onChange: (Boolean) -> Unit) {
    val on = field.ultracode ?: return
    item("ultracode") {
        // Its words begin where those of the models do.
        SwitchLine(text(R.string.ultracode), text(R.string.ultracode_does), on, onChange, Rounded)
        Hairline(Modifier.padding(horizontal = InList, vertical = 4.dp))
    }
}

/** The choice that leaves the model to Coy, and what there is to know of choosing at all. */
private fun LazyListScope.byCoy(field: ModelField, onPick: (ModelChoice?) -> Unit) {
    val name = field.byCoy ?: return
    items(field.about) { Text(it, Modifier.padding(horizontal = InList).padding(bottom = 8.dp), color = Coy.colors.muted, style = Type.body.breaking) }
    item("free") { Option(name, null, field.chosen == null, Rounded, InList) { onPick(null) } }
}

/** What has become of the choice, over all that can be chosen. */
private fun LazyListScope.told(field: ModelField) {
    if (field.refused) {
        item("refused") {
            val says = Modifier.padding(horizontal = InList, vertical = 8.dp).semantics { liveRegion = LiveRegionMode.Polite }
            Text(text(R.string.model_unset), says, color = Coy.colors.danger, style = Type.body.breaking)
        }
    } else if (field.going) {
        item("going") { Note(text(R.string.model_going), works = true) }
    }
}

@Composable
private fun Instead(models: ModelsRead, onAgain: () -> Unit) = when (models) {
    ModelsRead.Reading -> {
        Note(text(R.string.loading), works = true)
    }

    ModelsRead.Failed -> {
        Column(Modifier.padding(horizontal = InList, vertical = 12.dp), Arrangement.spacedBy(10.dp)) {
            Text(text(R.string.models_failed), color = Coy.colors.muted, style = Type.body.breaking)
            Act(text(R.string.try_again), onAgain)
        }
    }

    is ModelsRead.Known -> {
        Note(text(R.string.models_none))
    }
}

@Composable
private fun Note(says: String, works: Boolean = false) =
    Row(Modifier.padding(horizontal = InList, vertical = 12.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        if (works) WorkingMark(color = Coy.colors.muted)
        Text(says, color = Coy.colors.muted, style = Type.body.breaking)
    }
