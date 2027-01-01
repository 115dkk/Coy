package dev.dkk115.coy.ui.settings

import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.byValue
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TimePicker
import androidx.compose.material3.TimePickerDefaults
import androidx.compose.material3.Typography
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Entry
import dev.dkk115.coy.model.ModelChoice
import dev.dkk115.coy.model.ModelGroup
import dev.dkk115.coy.model.Say
import dev.dkk115.coy.model.Setting
import dev.dkk115.coy.model.SettingChange
import dev.dkk115.coy.model.SettingKind
import dev.dkk115.coy.ui.conversation.Field
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Choices
import dev.dkk115.coy.ui.parts.Choosing
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.IconAct
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.Option
import dev.dkk115.coy.ui.parts.Sheet
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.about
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.withText
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.in24Hours
import dev.dkk115.coy.words.text
import dev.dkk115.coy.words.title
import kotlinx.coroutines.flow.first
import java.time.LocalTime
import kotlin.math.floor
import kotlin.math.log10

// The sheets in which a setting is changed that is more than a switch. A choice counts as it is made; what is typed counts with a button, and is
// not thrown away without a question. A change that the computer did not take opens with what was wanted.

/** The sheet for [setting], if it has one. [kind]: as the person sees it. [entry]: of a list, the one to change; null for a new one. */
@Composable
internal fun ChangeSheet(
    setting: Setting,
    kind: SettingKind,
    entry: Entry?,
    refused: NotTaken?,
    models: List<ModelGroup>?,
    onChange: (SettingChange) -> Unit,
    onClose: () -> Unit,
) {
    val title = text(setting.title)
    when (kind) {
        is SettingKind.OneOf -> {
            Sheet(onClose) { OptionsDetail(title, setting.under, kind) { onChange(SettingChange.Chosen(it)) } }
        }

        is SettingKind.AModel -> {
            Sheet(onClose) { ModelDetail(title, setting.under, kind, models) { onChange(SettingChange.Model(it)) } }
        }

        is SettingKind.Number -> {
            Sheet(
                onClose,
            ) { NumberDetail(title, setting.under, kind, (refused?.change as? SettingChange.Amount)?.value) { onChange(SettingChange.Amount(it)) } }
        }

        is SettingKind.Time -> {
            val wanted = (refused?.change as? SettingChange.Text)?.text
            Sheet(onClose) { TimeDetail(title, setting.under, kind, wanted) { onChange(SettingChange.Text(it)) } }
        }

        is SettingKind.Written -> {
            WrittenSheet(title, setting.under, kind, (refused?.change as? SettingChange.Text)?.text, { onChange(SettingChange.Text(it)) }, onClose)
        }

        is SettingKind.Listed -> {
            val wanted = (refused?.change as? SettingChange.Entries)?.entries
            EntrySheet(title, kind, entry, wanted, { onChange(SettingChange.Entries(it)) }, onClose)
        }

        is SettingKind.Switch, is SettingKind.Further, is SettingKind.Shown, is SettingKind.Press -> {}
    }
}

/** A sheet in which something is typed: put away with something in it that is not saved, it asks, and comes back as it was. */
@Composable
private fun TypingSheet(changed: () -> Boolean, onClose: () -> Unit, content: @Composable () -> Unit) {
    var leaving by rememberSaveable { mutableStateOf(false) }
    if (leaving) Discarding(onClose) { leaving = false } else Sheet({ if (changed()) leaving = true else onClose() }, content)
}

/** What a setting is called and means, over what it is changed with. */
@Composable
private fun Detail(title: String, under: Say?, content: @Composable ColumnScope.() -> Unit) {
    Column(
        Modifier.fillMaxWidth().imePadding().verticalScroll(rememberScrollState()).padding(horizontal = Edge).padding(top = 18.dp, bottom = 16.dp),
        Arrangement.spacedBy(14.dp),
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(title, Modifier.semantics { heading() }, style = Type.title.breaking)
            if (under != null) Meaning(under)
        }
        content()
    }
}

@Composable
private fun Meaning(under: Say, modifier: Modifier = Modifier) = Text(text(under), modifier, color = Coy.colors.muted, style = Type.body.breaking)

/** How far a line of a list in a sheet stands from the list's edge, so that its words begin where the title does. */
private val InList = 12.dp

private val Rounded = Modifier.clip(RoundedCornerShape(12.dp))

@Composable
internal fun OptionsDetail(title: String, under: Say?, kind: SettingKind.OneOf, onPick: (String) -> Unit) {
    Choosing(title) {
        if (under != null) item("meaning") { Meaning(under, Modifier.padding(horizontal = InList).padding(bottom = 8.dp)) }
        items(kind.options, key = { "option/${it.id}" }) { option ->
            Option(text(option.title), option.under?.let { text(it) }, option.id == kind.chosen, Rounded, InList) { onPick(option.id) }
        }
    }
}

/**
 * The models by their providers, in the order of the desktop's list, and then how much the chosen one is to think, where it can be told.
 * [models]: null while they are read.
 */
@Composable
internal fun ModelDetail(title: String, under: Say?, kind: SettingKind.AModel, models: List<ModelGroup>?, onPick: (ModelChoice?) -> Unit) {
    val colors = Coy.colors
    var next by rememberSaveable { mutableStateOf<Pair<String, String>?>(null) }
    val query = rememberTextFieldState()
    // By providers each with a name over them, and what stands before the first.
    val before = (if (under != null) 1 else 0) + (if (kind.none != null) 1 else 0)
    val list = rememberLazyListState(remember { models.orEmpty().placeOf(kind.chosen, before) })
    val chosen = kind.chosen
    val model = next?.let { (provider, id) -> models?.find { it.provider == provider }?.models?.find { it.id == id } }
    if (model != null) {
        val (provider, id) = next ?: return
        val holds = chosen?.takeIf { it.provider == provider && it.model == id }
        Choosing(model.name, onBack = { next = null }) {
            item("name") { Text(text(R.string.effort), Modifier.padding(horizontal = InList, vertical = 6.dp), color = colors.muted, style = Type.label) }
            item("usual") {
                Option(text(R.string.default_value), null, holds != null && holds.effort == null, Rounded, InList) { onPick(ModelChoice(provider, id)) }
            }
            items(model.efforts, key = { "effort/$it" }) { effort ->
                Option(effortName(effort), null, holds?.effort == effort, Rounded, InList) { onPick(ModelChoice(provider, id, effort)) }
            }
        }
        return
    }
    val many = models.orEmpty().sumOf { it.models.size } > FEW
    val asked = query.text.trim().toString()
    // As high as it can be while somebody searches in it: the field would run away from under the finger.
    Choosing(
        title,
        modifier = if (many) Modifier.fillMaxHeight().imePadding() else Modifier,
        list = list,
        above = {
            if (many) {
                Framed(query, text(R.string.search_models), text(R.string.search_models), code = false, Modifier.padding(horizontal = Edge, vertical = 6.dp))
            }
        },
    ) {
        if (asked.isEmpty()) {
            if (under != null) item("meaning") { Meaning(under, Modifier.padding(horizontal = InList).padding(bottom = 8.dp)) }
            kind.none?.let { none -> item("none") { Option(text(none), null, chosen == null, Rounded, InList) { onPick(null) } } }
        }
        if (models == null) {
            item("reading") {
                Row(Modifier.padding(horizontal = InList, vertical = 16.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                    WorkingMark(color = colors.muted)
                    Text(text(R.string.loading), color = colors.muted, style = Type.body)
                }
            }
        } else {
            val found = models.found(asked)
            if (found.isEmpty()) {
                item("nothing") {
                    val says = if (asked.isEmpty()) R.string.models_none else R.string.nothing_to_show
                    Text(text(says), Modifier.padding(horizontal = InList, vertical = 16.dp), color = colors.muted, style = Type.body.breaking)
                }
            }
            found.forEach { group ->
                item("provider/${group.provider}") {
                    val place = Modifier.padding(start = InList, end = InList, top = 14.dp, bottom = 4.dp).semantics { heading() }
                    Text(group.title(), place, color = colors.muted, style = Type.label)
                }
                items(group.models, key = { "model/${group.provider}/${it.id}" }) { one ->
                    val holds = chosen?.provider == group.provider && chosen.model == one.id
                    Option(one.name, one.about(chosen?.effort?.takeIf { holds }), holds, Rounded, InList) {
                        if (one.efforts.isEmpty()) onPick(ModelChoice(group.provider, one.id)) else next = group.provider to one.id
                    }
                }
            }
        }
    }
}

/** With more models than this nobody looks for one by scrolling. */
private const val FEW = 12

/** Where the list begins so that [chosen] is seen, a little below its top. */
internal fun List<ModelGroup>.placeOf(chosen: ModelChoice?, before: Int): Int {
    if (chosen == null) return 0
    var place = before
    for (group in this) {
        val at = if (group.provider == chosen.provider) group.models.indexOfFirst { it.id == chosen.model } else -1
        if (at >= 0) return (place + 1 + at - 2).coerceAtLeast(0)
        place += 1 + group.models.size
    }
    return 0
}

/** Those whose name, or that of their provider, has each word of [asked] in it. */
internal fun List<ModelGroup>.found(asked: String): List<ModelGroup> {
    val words = asked.split(' ').filter { it.isNotEmpty() }
    if (words.isEmpty()) return filter { it.models.isNotEmpty() }
    return map { group ->
        group.copy(models = group.models.filter { one -> words.all { "${group.name} ${one.name} ${one.id}".contains(it, ignoreCase = true) } })
    }.filter { it.models.isNotEmpty() }
}

/** Minus and plus for the thumb, and the keyboard for who touches the number. [wanted]: what the computer did not take. */
@Composable
internal fun NumberDetail(title: String, under: Say?, kind: SettingKind.Number, wanted: Long?, onSave: (Long) -> Unit) {
    val colors = Coy.colors
    val resources = LocalResources.current
    val field = rememberTextFieldState("${wanted ?: kind.value}")
    val value = field.text.toString().toLongOrNull()
    val fits = value != null && value in kind.least..kind.most
    val step = remember(kind) { stepOf(kind.least, kind.most) }
    val save = { if (value != null && fits) onSave(value) }

    fun go(way: Int) = field.setTextAndPlaceCursorAtEnd("${stepped(value ?: kind.value, way, step).coerceIn(kind.least, kind.most)}")
    Detail(title, under) {
        Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(6.dp), Alignment.CenterHorizontally) {
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                IconAct(Icons.Minus, text(R.string.decrease), { go(-1) }, enabled = (value ?: kind.value) > kind.least, plate = colors.plate)
                Field(
                    field,
                    "",
                    Modifier.weight(1f, fill = false).width(150.dp.withText()).border(1.dp, colors.border, RoundedCornerShape(14.dp)),
                    onSend = save,
                    name = title,
                    around = PaddingValues(horizontal = 12.dp, vertical = 11.dp),
                    style = Type.page.copy(textAlign = TextAlign.Center, fontFeatureSettings = "tnum"),
                    keyboard = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Done),
                    onKey = { save() },
                    takes = if (kind.least < 0) SignedDigits else Digits,
                )
                IconAct(Icons.Plus, text(R.string.increase), { go(1) }, enabled = (value ?: kind.value) < kind.most, plate = colors.plate)
            }
            val bounds = text(R.string.from_to, resources.number(kind.least), resources.number(kind.most))
            Text(bounds, color = if (fits) colors.muted else colors.danger, style = Type.meta)
        }
        Act(text(R.string.save), save, Modifier.fillMaxWidth(), Look.Filled, enabled = fits && value != kind.value)
    }
}

private val Digits = InputTransformation.byValue { _, now -> now.filter { it.isDigit() }.take(MOST_DIGITS) }

private val SignedDigits =
    InputTransformation.byValue { _, now -> (if (now.startsWith('-')) "-" else "") + now.filter { it.isDigit() }.take(MOST_DIGITS) }

/** What a whole number has room for. */
private const val MOST_DIGITS = 18

/** A time of day as the computer writes it; null for what is none. */
internal fun timeOf(text: String): LocalTime? = runCatching { LocalTime.parse(text) }.getOrNull()

/** The clock of the phone's own alarm, with 12 or 24 hours as the phone is set. [wanted]: what the computer did not take. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun TimeDetail(title: String, under: Say?, kind: SettingKind.Time, wanted: String?, onSave: (String) -> Unit) {
    val colors = Coy.colors
    val from = remember(kind, wanted) { timeOf(wanted ?: kind.at) ?: LocalTime.MIDNIGHT }
    val clock = rememberTimePickerState(from.hour, from.minute, in24Hours() ?: true)
    val now = LocalTime.of(clock.hour, clock.minute)
    val plate =
        TimePickerDefaults.colors(
            clockDialColor = colors.plate,
            clockDialSelectedContentColor = colors.onFill,
            selectorColor = colors.fill,
            timeSelectorContainerColor = colors.plate,
            periodSelectorContainerColor = colors.plate,
            periodSelectorBorderColor = colors.border,
        )
    Detail(title, under) {
        val density = LocalDensity.current
        // The dial keeps its size, so its 24 numbers would lie on each other in the largest text.
        CompositionLocalProvider(LocalDensity provides Density(density.density, density.fontScale.coerceAtMost(DIAL_SCALE))) {
            MaterialTheme(typography = MaterialTheme.typography.ofCoy()) { TimePicker(clock, Modifier.align(Alignment.CenterHorizontally), plate) }
        }
        Act(text(R.string.save), { onSave("$now") }, Modifier.fillMaxWidth(), Look.Filled, enabled = now != timeOf(kind.at))
    }
}

private const val DIAL_SCALE = 1.2f

/** What the clock is written with, in the app's own letters. */
private fun Typography.ofCoy(): Typography {
    val family = Type.body.fontFamily
    return copy(
        displayLarge = displayLarge.copy(fontFamily = family),
        bodyLarge = bodyLarge.copy(fontFamily = family),
        titleMedium = titleMedium.copy(fontFamily = family),
    )
}

/** By how much a press of plus or minus goes on: by one where that gets somewhere, else by a round part of the way. */
internal fun stepOf(least: Long, most: Long): Long {
    val way = most.toDouble() - least.toDouble()
    if (way <= 200) return 1
    var step = 1L
    repeat(floor(log10((way + 1) / 100)).toInt()) { step *= 10 }
    return step
}

/** The next number in that direction that is a multiple of [step]. */
internal fun stepped(value: Long, way: Int, step: Long): Long =
    if (way > 0) Math.floorDiv(value, step) * step + step else -(Math.floorDiv(-value, step) * step + step)

/** One line of text. [wanted]: what the computer did not take. */
@Composable
private fun WrittenSheet(title: String, under: Say?, kind: SettingKind.Written, wanted: String?, onSave: (String) -> Unit, onClose: () -> Unit) {
    val field = rememberTextFieldState(wanted ?: kind.holds)
    val changed = { !field.text.contentEquals(kind.holds) }
    TypingSheet(changed, onClose) {
        Detail(title, under) {
            val save = { if (changed()) onSave(field.text.toString().trim()) else onClose() }
            Framed(field, title, kind.hint?.let { text(it) }.orEmpty(), kind.code, Modifier.takesKeys(), onDone = save)
            Choices {
                kind.usual?.let { usual ->
                    Act(text(R.string.reset_default), { field.setTextAndPlaceCursorAtEnd(usual) }, enabled = !field.text.contentEquals(usual))
                }
                Act(text(R.string.save), save, look = Look.Filled, enabled = changed())
            }
        }
    }
}

/** An entry of a list. Several lines that are pasted into a new one are as many entries. [wanted]: the list that the computer did not take. */
@Composable
private fun EntrySheet(title: String, kind: SettingKind.Listed, entry: Entry?, wanted: List<Entry>?, onSave: (List<Entry>) -> Unit, onClose: () -> Unit) {
    val begins = remember { wanted?.let { lost(kind.entries, entry, it) } ?: entry ?: Entry("") }
    val first = rememberTextFieldState(begins.first)
    val second = rememberTextFieldState(begins.second)
    val from = entry ?: Entry("")
    val changed = { !first.text.contentEquals(from.first) || !second.text.contentEquals(from.second) }
    val ready = first.text.isNotBlank() && changed()
    val save = {
        val typed = first.text.lines().map { it.trim() }.filter { it.isNotEmpty() }.map { Entry(it, second.text.toString().trim()) }
        if (ready) onSave(kind.entries.with(entry, typed))
    }
    TypingSheet(changed, onClose) {
        Detail(title, null) {
            // Whoever adds one comes to type. An entry that is there may be to be removed.
            val keys = if (entry == null) Modifier.takesKeys() else Modifier
            Named(text(kind.first)) {
                Framed(
                    first,
                    text(kind.first),
                    "",
                    kind.code,
                    keys,
                    action = if (kind.second == null) ImeAction.Done else ImeAction.Next,
                    takes = null,
                    onDone = save.takeIf { kind.second == null },
                )
            }
            kind.second?.let { name -> Named(text(name)) { Framed(second, text(name), "", code = false, onDone = save) } }
            if (entry == null) {
                Act(text(R.string.add), save, Modifier.fillMaxWidth(), Look.Filled, enabled = ready)
            } else {
                Choices {
                    Act(text(R.string.remove), { onSave(kind.entries.with(entry, emptyList())) }, look = Look.Danger)
                    Act(text(R.string.save), save, look = Look.Filled, enabled = ready)
                }
            }
        }
    }
}

/** The list with [typed] in the place of [entry], and at its end where that is null or went meanwhile. */
internal fun List<Entry>.with(entry: Entry?, typed: List<Entry>): List<Entry> {
    val at = if (entry == null) -1 else indexOf(entry)
    return if (at < 0) this + typed else take(at) + typed + drop(at + 1)
}

/** What was typed for [entry], or for a new one, in the list that the computer did not take. */
internal fun lost(entries: List<Entry>, entry: Entry?, wanted: List<Entry>): Entry? {
    val typed = wanted.filter { it !in entries }.singleOrNull() ?: return null
    return typed.takeIf { wanted == entries.with(entry, listOf(typed)) }
}

/** The field has the keyboard from the beginning. It comes with the window: one that is not in front yet does not get it. */
@Composable
internal fun Modifier.takesKeys(): Modifier {
    val place = remember { FocusRequester() }
    val window = LocalWindowInfo.current
    LaunchedEffect(place, window) {
        snapshotFlow { window.isWindowFocused }.first { it }
        place.requestFocus()
    }
    return focusRequester(place)
}
