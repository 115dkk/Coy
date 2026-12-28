package dev.dkk115.coy.ui.settings

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Entry
import dev.dkk115.coy.model.ModelGroup
import dev.dkk115.coy.model.Say
import dev.dkk115.coy.model.Setting
import dev.dkk115.coy.model.SettingChange
import dev.dkk115.coy.model.SettingKind
import dev.dkk115.coy.ui.parts.Confirming
import dev.dkk115.coy.ui.parts.LinkWords
import dev.dkk115.coy.ui.parts.Notice
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text

/** What is open over the page: a setting that is being changed, and of a list the [entry]; null for one that is to come. */
data class Opened(val setting: String, val entry: Entry? = null) {
    companion object {
        val Saver =
            listSaver<Opened?, String>(
                save = { it?.run { listOfNotNull(setting, entry?.first, entry?.second) }.orEmpty() },
                restore = { saved -> Opened(saved[0], saved.getOrNull(1)?.let { Entry(it, saved[2]) }) },
            )
    }
}

/**
 * A page of the computer's settings (docs/adr/0042). Which groups and settings it has is told by the computer; here is how each kind of them
 * looks and is changed.
 *
 * [title]: what led here is called so, for as long as the page has none of its own. [computer]: whose settings they are. [link]: how the
 * computer stands when it is not simply there. [models]: those that a setting can have; null while they are read. [first]: the setting that
 * the page opens with.
 */
@Composable
fun ConfigScreen(
    state: ConfigState,
    title: String?,
    computer: String,
    models: List<ModelGroup>?,
    actions: ConfigActions,
    modifier: Modifier = Modifier,
    link: LinkWords? = null,
    first: Opened? = null,
) {
    // The line under the title says how it stands while it is tried: nothing on the page moves for a moment without a network.
    val under = link?.what?.takeIf { link.trying } ?: computer
    if (state is ConfigState.There) {
        key(state.page.id) { Configuring(state, under, models, actions, modifier, link, first) }
        return
    }
    SettingsPage(title ?: text(R.string.settings), actions.back, modifier, under) {
        when {
            link != null && !link.trying -> Unreached(link, actions.again)
            state is ConfigState.Refused -> Unread(state.why, actions.again)
            state is ConfigState.OldComputer -> Notice(text(R.string.computer_must_update, computer), text(R.string.computer_settings_old))
            state is ConfigState.Gone -> Notice(text(R.string.no_longer_there), null)
            else -> Reading()
        }
    }
}

/** [why]: null where the computer does not say. */
@Composable
private fun Unread(why: Say?, onAgain: () -> Unit) =
    Notice(text(R.string.settings_failed), why?.let { text(it) }, button = text(R.string.try_again), onClick = onAgain)

/** The computer does not answer: how that stands, and what can be done about it. */
@Composable
internal fun Unreached(link: LinkWords, onAgain: () -> Unit) =
    Notice(link.what, link.how, button = text(R.string.connect_again).takeIf { link.again }, onClick = onAgain, last = link.last)

/** Most pages are there before anybody could read this, and then it does not come at all. */
@Composable
internal fun Reading() {
    if (!rememberLasting(true, READING_MS)) return
    Row(
        Modifier.semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
        Arrangement.spacedBy(10.dp),
        Alignment.CenterVertically,
    ) {
        WorkingMark(color = Coy.colors.muted)
        Text(text(R.string.loading), color = Coy.colors.muted, style = Type.body)
    }
}

private const val READING_MS = 350L

@Composable
private fun Configuring(
    state: ConfigState.There,
    under: String,
    models: List<ModelGroup>?,
    actions: ConfigActions,
    modifier: Modifier,
    link: LinkWords?,
    first: Opened?,
) {
    val page = state.page
    val form = rememberForm(page)
    val scroll = rememberScrollState()
    var opened by rememberSaveable(stateSaver = Opened.Saver) { mutableStateOf(first) }
    var asked by remember { mutableStateOf<Asked?>(null) }
    var leaving by rememberSaveable { mutableStateOf(false) }
    val changing =
        Changing(
            now = { form?.now(it) ?: it.kind.after(state.going[it.id]) },
            going = state.going.keys,
            refused = state.refused,
            there = link == null || link.trying,
            form = form,
            models = models,
            open = { setting, entry -> opened = Opened(setting.id, entry) },
            page = actions.open,
        ) { setting, change ->
            if (form != null && change != SettingChange.Pressed) {
                form.take(setting, change)
                opened = null
            } else if (setting.asksFor(change) != null) {
                // What was typed stays until the person has said yes.
                asked = Asked(setting, change)
            } else {
                opened = null
                actions.change(setting.id, form?.let { SettingChange.Filled(it.fields) } ?: change)
            }
        }
    val setting = opened?.let { one -> page.settings.find { it.id == one.setting } }
    val kind = setting?.let(changing.now)
    if (setting != null && kind is SettingKind.Written && kind.lines) {
        Editor(setting, kind, state.refused[setting.id], under, { changing.change(setting, SettingChange.Text(it)) }, { opened = null }, modifier)
    } else {
        val leave = { if (form?.touched == true) leaving = true else actions.back() }
        if (form?.touched == true) BackHandler(onBack = leave)
        Page(state, leave, under, link, changing, actions.again, scroll, modifier)
        if (setting != null && kind != null) {
            ChangeSheet(setting, kind, opened?.entry, state.refused[setting.id], models, { changing.change(setting, it) }) { opened = null }
        }
    }
    asked?.let { (one, change) ->
        val asks = one.asks ?: return@let
        Confirming(
            text(asks.title),
            text(asks.what),
            text(asks.button),
            {
                asked = null
                opened = null
                actions.change(one.id, form?.let { SettingChange.Filled(it.fields) } ?: change)
            },
            { asked = null },
            asks.danger,
        )
    }
    if (leaving) {
        Discarding(actions.back) { leaving = false }
    }
}

/** A change that the person is asked about before it is made. */
private data class Asked(val setting: Setting, val change: SettingChange)

/** What was typed is about to go. */
@Composable
internal fun Discarding(onDiscard: () -> Unit, onClose: () -> Unit) =
    Confirming(text(R.string.discard_ask), text(R.string.discard_what), text(R.string.discard), onDiscard, onClose, stay = text(R.string.keep_editing))

@Composable
private fun Page(
    state: ConfigState.There,
    onBack: () -> Unit,
    under: String,
    link: LinkWords?,
    changing: Changing,
    onAgain: () -> Unit,
    scroll: ScrollState,
    modifier: Modifier,
) {
    val groups = state.page.groups.filter { it.items.isNotEmpty() || it.under != null }
    SettingsPage(text(state.page.title), onBack, modifier, under, scroll) {
        if (link != null && !link.trying) Unreached(link, onAgain)
        if (groups.isEmpty()) Text(text(R.string.nothing_to_show), color = Coy.colors.muted, style = Type.body)
        groups.forEach { ConfigGroup(it, changing) }
    }
}
