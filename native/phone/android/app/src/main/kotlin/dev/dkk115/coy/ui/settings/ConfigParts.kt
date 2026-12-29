package dev.dkk115.coy.ui.settings

import android.content.res.Resources
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.byValue
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Entry
import dev.dkk115.coy.model.ModelChoice
import dev.dkk115.coy.model.ModelGroup
import dev.dkk115.coy.model.Say
import dev.dkk115.coy.model.Setting
import dev.dkk115.coy.model.SettingChange
import dev.dkk115.coy.model.SettingKind
import dev.dkk115.coy.model.SettingsGroup
import dev.dkk115.coy.ui.conversation.Field
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Group
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Line
import dev.dkk115.coy.ui.parts.Lines
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.NOT_NOW
import dev.dkk115.coy.ui.parts.Pressable
import dev.dkk115.coy.ui.parts.SwitchLine
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.withoutDisguise
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.clock
import dev.dkk115.coy.words.text
import dev.dkk115.coy.words.written
import kotlinx.coroutines.delay
import java.text.NumberFormat

/** What the lines of a page need besides their settings. */
internal class Changing(
    /** The setting as the person sees it: with the change that is on its way. */
    val now: (Setting) -> SettingKind,
    val going: Set<String>,
    val refused: Map<String, NotTaken>,
    /** The computer is there, and can be told. */
    val there: Boolean,
    val form: Form?,
    val models: List<ModelGroup>?,
    /** The setting is to be changed in a sheet or on a page of its own; of a list this entry, or a new one. */
    val open: (Setting, Entry?) -> Unit,
    val page: (String) -> Unit,
    val change: (Setting, SettingChange) -> Unit,
) {
    /** Pressed once more while that is under way, it would be done twice. */
    fun press(setting: Setting) {
        if (setting.id !in going) change(setting, SettingChange.Pressed)
    }

    fun takes(setting: Setting) = there && setting.enabled && (form == null || Form.has(setting.kind))
}

/** Settings that belong together. Those that are a line each share a card; a list has its own, and so has a field of a form. */
@Composable
internal fun ConfigGroup(group: SettingsGroup, changing: Changing) {
    val title = group.title?.let { text(it) }
    Group(title) {
        group.items.cards(changing.form != null).forEachIndexed { place, card ->
            val one = card.first()
            val kind = changing.now(one)
            val name = text(one.title).takeUnless { it == title && place == 0 }
            val alone = one.standsAlone(changing.form != null)
            Column(Modifier.padding(top = if (alone && place > 0) 10.dp else 0.dp)) {
                when {
                    !alone -> Lines(*card.map { @Composable { SettingLine(it, changing) } }.toTypedArray())
                    kind is SettingKind.Listed -> ListedCard(one, kind, name, changing)
                    kind is SettingKind.Written && changing.form != null -> FormField(one, kind, changing.form, changing)
                    kind is SettingKind.Press -> FormPress(one, kind, changing)
                }
            }
        }
        group.under?.let { Text(text(it), Modifier.padding(horizontal = 14.dp), color = Coy.colors.muted, style = Type.meta.breaking) }
    }
}

private fun Setting.standsAlone(form: Boolean) = kind is SettingKind.Listed || (form && (kind is SettingKind.Press || kind is SettingKind.Written))

/** Which of them stand in a card together, in their order. */
internal fun List<Setting>.cards(form: Boolean): List<List<Setting>> {
    val cards = ArrayList<MutableList<Setting>>()
    var alone = true
    for (one in this) {
        val own = one.standsAlone(form)
        if (own || alone) cards += mutableListOf(one) else cards.last() += one
        alone = own
    }
    return cards
}

@Composable
private fun SettingLine(setting: Setting, changing: Changing) {
    val kind = changing.now(setting)
    val title = text(setting.title)
    val under = setting.under?.let { text(it) }
    val enabled = changing.takes(setting)
    val busy = rememberLasting(setting.id in changing.going, UNDER_WAY_MS)
    val why = changing.refused[setting.id]?.why
    // What a setting means is said where it is changed, so that the page stays short. Of a model it says what is missing, and that has to be
    // seen here, as has why something cannot be changed.
    val meaning = under.takeIf { !setting.enabled || kind is SettingKind.AModel || kind is SettingKind.Further || kind is SettingKind.Shown }
    val below: (@Composable () -> Unit)? =
        if (why == null && meaning == null) {
            null
        } else {
            {
                if (meaning != null) Text(meaning, Modifier.alpha(if (changing.there) 1f else NOT_NOW), Coy.colors.muted, style = Type.meta.breaking)
                if (why != null) Wrong(why)
            }
        }
    val opens =
        @Composable { value: String? ->
            Line(
                title,
                Modifier.semantics { role = Role.Button },
                under = value,
                mark = Icons.Unfold,
                enabled = enabled,
                busy = busy,
                below = below,
            ) { changing.open(setting, null) }
        }
    when (kind) {
        is SettingKind.Switch -> {
            val wrong: (@Composable () -> Unit)? = why?.let { { Wrong(it) } }
            SwitchLine(title, under, kind.on, { changing.change(setting, SettingChange.On(it)) }, enabled = enabled, busy = busy, below = wrong)
        }

        is SettingKind.OneOf -> {
            opens(kind.options.find { it.id == kind.chosen }?.let { text(it.title) })
        }

        is SettingKind.Number -> {
            opens(LocalResources.current.number(kind.value))
        }

        is SettingKind.Time -> {
            opens(timeOf(kind.at)?.let { LocalResources.current.clock(it) } ?: kind.at)
        }

        is SettingKind.AModel -> {
            val chosen = kind.chosen
            Line(
                title,
                Modifier.semantics { role = Role.Button },
                under = if (chosen == null) kind.none?.let { text(it) } else changing.models.nameOf(chosen),
                more = chosen?.effort?.let(::effortName),
                mark = Icons.Unfold,
                enabled = enabled,
                busy = busy,
                below = below,
            ) { changing.open(setting, null) }
        }

        is SettingKind.Written -> {
            Line(
                title,
                Modifier.semantics { role = Role.Button },
                mark = if (kind.lines) Icons.Right else Icons.Unfold,
                enabled = enabled,
                busy = busy,
                below = {
                    Beginning(kind, Modifier.alpha(if (enabled) 1f else NOT_NOW))
                    below?.invoke()
                },
            ) { changing.open(setting, null) }
        }

        is SettingKind.Further -> {
            Line(title, under = kind.says?.let { text(it) }, enabled = enabled, below = below) { changing.page(kind.page) }
        }

        is SettingKind.Shown -> {
            Line(title, under = text(kind.says), below = below)
        }

        is SettingKind.Press -> {
            val tint = if (kind.danger) Coy.colors.danger else Coy.colors.accent
            val wrong: (@Composable () -> Unit)? = why?.let { { Wrong(it) } }
            Line(title, under = under, tint = tint, leads = false, enabled = enabled, busy = busy, below = wrong) { changing.press(setting) }
        }

        // It has a card of its own.
        is SettingKind.Listed -> {}
    }
}

/** How a text begins. That the usual one holds is said in a word: nobody has written it. */
@Composable
private fun Beginning(kind: SettingKind.Written, modifier: Modifier) {
    val usual = kind.usual != null && kind.holds == kind.usual
    val begins = remember(kind.text) { kind.text.lineSequence().map { it.trim() }.filter { it.isNotEmpty() }.take(2).joinToString("\n") { it.take(200) } }
    val says = if (usual) text(R.string.default_value) else begins.ifEmpty { kind.hint?.let { text(it) }.orEmpty() }
    if (says.isEmpty()) return
    val style = if (kind.code && !usual && begins.isNotEmpty()) Type.code else Type.body.breaking
    Text(says, modifier, color = Coy.colors.muted, style = style, maxLines = 2, overflow = TextOverflow.Ellipsis)
}

/** Why the computer did not take a change. */
@Composable
internal fun Wrong(why: Say, modifier: Modifier = Modifier) =
    Text(text(why), modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = Coy.colors.danger, style = Type.body.breaking)

/** A list that a person keeps: an entry is pressed to be changed or removed, and the last line adds one. [name]: null where it stands above. */
@Composable
private fun ListedCard(setting: Setting, kind: SettingKind.Listed, name: String?, changing: Changing) {
    val colors = Coy.colors
    val enabled = changing.takes(setting)
    var whole by rememberSaveable(setting.id) { mutableStateOf(false) }
    val folds = !whole && kind.entries.size > FOLDED + 2
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (name != null) Text(name, Modifier.semantics { heading() }, color = colors.muted, style = Type.label)
        setting.under?.let { Text(text(it), color = colors.muted, style = Type.body.breaking) }
        val shown = if (folds) kind.entries.take(FOLDED) else kind.entries
        val entries = shown.map { entry -> @Composable { EntryLine(entry, kind.code, enabled) { changing.open(setting, entry) } } }
        val rest = @Composable { Line(text(R.string.show_more), under = "+${kind.entries.size - FOLDED}", mark = Icons.Unfold) { whole = true } }
        val add =
            @Composable {
                Line(
                    text(R.string.add),
                    icon = Icons.Plus,
                    tint = colors.accent,
                    leads = false,
                    enabled = enabled,
                    busy = rememberLasting(setting.id in changing.going, UNDER_WAY_MS),
                    below = changing.refused[setting.id]?.let { { Wrong(it.why) } },
                ) {
                    // The new one comes last, and is to be seen.
                    whole = true
                    changing.open(setting, null)
                }
            }
        Lines(*entries.toTypedArray(), *(if (folds) arrayOf(rest) else emptyArray()), add)
    }
}

/** So many entries of a long list are shown until somebody wants all: what stands below it is to be reached too. */
private const val FOLDED = 12

@Composable
private fun EntryLine(entry: Entry, code: Boolean, enabled: Boolean, onOpen: () -> Unit) {
    val colors = Coy.colors
    val row = @Composable {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 52.dp).padding(start = 14.dp, end = 10.dp, top = 8.dp, bottom = 8.dp),
            Arrangement.spacedBy(10.dp),
            Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f), Arrangement.spacedBy(1.dp)) {
                // Whoever has written it, nothing in it is to look like something else.
                Text(withoutDisguise(entry.first), style = if (code) Type.code else Type.entry.breaking, maxLines = 4, overflow = TextOverflow.Ellipsis)
                if (entry.second.isNotEmpty()) {
                    Text(entry.second, color = colors.muted, style = Type.meta.breaking, maxLines = 2, overflow = TextOverflow.Ellipsis)
                }
            }
            Glyph(Icons.Pencil, size = 16.dp, tint = colors.muted)
        }
    }
    if (enabled) {
        Pressable(onOpen, Modifier.fillMaxWidth().semantics { role = Role.Button }) { row() }
    } else {
        Row(Modifier.alpha(NOT_NOW).semantics(mergeDescendants = true) { disabled() }) { row() }
    }
}

/** A field of a form, which is written in where it stands. */
@Composable
private fun FormField(setting: Setting, kind: SettingKind.Written, form: Form, changing: Changing) {
    val name = text(setting.title)
    val field = form.written.getValue(setting.id)
    Named(name) {
        val hint = kind.hint?.let { text(it) }.orEmpty()
        Framed(field, name, hint, kind.code, enabled = changing.takes(setting), action = ImeAction.Next, lines = if (kind.lines) 4 else 1)
        setting.under?.let { Text(text(it), color = Coy.colors.muted, style = Type.meta.breaking) }
        changing.refused[setting.id]?.let { Wrong(it.why) }
    }
}

/** What sends the form. */
@Composable
private fun FormPress(setting: Setting, kind: SettingKind.Press, changing: Changing) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        changing.refused[setting.id]?.let { Wrong(it.why) }
        val look = if (kind.danger) Look.Danger else Look.Filled
        val enabled = changing.takes(setting) && !rememberLasting(setting.id in changing.going, UNDER_WAY_MS)
        Act(text(setting.title), { changing.press(setting) }, Modifier.fillMaxWidth(), look, enabled = enabled)
        setting.under?.let { Text(text(it), Modifier.padding(horizontal = 14.dp), color = Coy.colors.muted, style = Type.meta.breaking) }
    }
}

/** A field under its name. */
@Composable
internal fun Named(name: String, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    Column(modifier.fillMaxWidth(), Arrangement.spacedBy(6.dp)) {
        // To a screen reader the field says it itself.
        Text(name, Modifier.clearAndSetSemantics { }, color = Coy.colors.muted, style = Type.label)
        content()
    }
}

/** A field in its frame. Of a single line it goes on in the next one where that is long, and Enter ends it; of more [lines] Enter makes one. */
@Composable
internal fun Framed(
    field: TextFieldState,
    name: String,
    hint: String,
    code: Boolean,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    action: ImeAction = ImeAction.Done,
    lines: Int = 1,
    takes: InputTransformation? = OneLine.takeIf { lines == 1 },
    onDone: (() -> Unit)? = null,
) {
    val focus = LocalFocusManager.current
    // The Enter of a keyboard of its own does what that of the phone's says.
    val enter = { event: KeyEvent ->
        val ends = lines == 1 && (event.key == Key.Enter || event.key == Key.NumPadEnter)
        if (ends && event.type == KeyEventType.KeyDown) onDone?.invoke() ?: focus.moveFocus(FocusDirection.Next)
        ends
    }
    Field(
        field,
        hint,
        modifier
            .fillMaxWidth()
            .alpha(if (enabled) 1f else NOT_NOW)
            .border(1.dp, Coy.colors.border, RoundedCornerShape(14.dp))
            .onPreviewKeyEvent(enter),
        name = name,
        around = PaddingValues(14.dp),
        style = typed(code),
        keyboard = keysFor(code, action),
        onKey = onDone?.let { done -> { done() } },
        takes = takes,
        enabled = enabled,
    )
}

/** What is pasted into a field of one line stays one: its lines go on after each other. */
private val OneLine = InputTransformation.byValue { _, now -> if (now.contains('\n')) now.replace(Regex("\\s*\\n\\s*"), " ") else now }

/** Text while it is typed. Its lines are broken as they come: to weigh a whole paragraph with every letter takes too long in a long one. */
internal fun typed(code: Boolean): TextStyle =
    (if (code) Type.code else Type.reading.copy(lineHeight = Type.title.lineHeight)).copy(lineBreak = LineBreak.Simple)

/** No key corrects what a program is to read. */
internal fun keysFor(code: Boolean, action: ImeAction = ImeAction.Default) = KeyboardOptions(
    capitalization = if (code) KeyboardCapitalization.None else KeyboardCapitalization.Sentences,
    autoCorrectEnabled = if (code) false else null,
    imeAction = action,
)

/** Whether [holds] has done so for [ms]: what is over at once is not worth a sign that comes and goes. */
@Composable
internal fun rememberLasting(holds: Boolean, ms: Long): Boolean {
    var lasting by remember { mutableStateOf(false) }
    LaunchedEffect(holds) {
        if (holds) delay(ms)
        lasting = holds
    }
    return holds && lasting
}

internal const val UNDER_WAY_MS = 500L

internal fun Resources.number(value: Long): String = NumberFormat.getIntegerInstance(written).format(value)

/** What the model is called; its id where the list does not have it, as when its provider is signed out. */
internal fun List<ModelGroup>?.nameOf(choice: ModelChoice): String =
    this?.find { it.provider == choice.provider }?.models?.find { it.id == choice.model }?.name ?: choice.model

/** The desktop has these words in every language as they are here (`CONTEXT_KEYS` in coy-i18n). */
internal fun effortName(effort: String): String = if (effort == "xhigh") "XHigh" else effort.replaceFirstChar(Char::uppercase)
