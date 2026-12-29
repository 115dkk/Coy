package dev.dkk115.coy.ui.settings

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.saveable.mapSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.snapshots.SnapshotStateMap
import dev.dkk115.coy.model.Say
import dev.dkk115.coy.model.Setting
import dev.dkk115.coy.model.SettingChange
import dev.dkk115.coy.model.SettingKind
import dev.dkk115.coy.model.SettingsPage

/** A page of the computer's settings, as far as the phone has it. Whether the computer is there is told beside it. */
sealed interface ConfigState {
    data object Loading : ConfigState

    /**
     * [page]: as the computer last told it. [going]: the changes that are on their way to it, by the setting. The screen shows them as made, so
     * that a switch turns under the finger. [refused]: those that it did not take, until the person changes the same setting again.
     */
    @Immutable
    data class There(val page: SettingsPage, val going: Map<String, SettingChange> = emptyMap(), val refused: Map<String, NotTaken> = emptyMap()) :
        ConfigState {
        /** The person has made a [change], and it goes to the computer now. */
        fun sends(setting: String, change: SettingChange): There = copy(going = going + (setting to change), refused = refused - setting)

        /** The computer has made it, and answers with the page as it is then. A later change of the same setting is still on its way. */
        fun took(setting: String, change: SettingChange, page: SettingsPage): There = copy(page = page, going = going.without(setting, change))

        fun refuses(setting: String, change: SettingChange, why: Say): There = if (going[setting] == change) {
            copy(going = going - setting, refused = refused + (setting to NotTaken(change, why)))
        } else {
            this
        }

        private fun Map<String, SettingChange>.without(setting: String, change: SettingChange) = if (this[setting] == change) this - setting else this
    }

    /** Coy on the computer knows nothing of settings that are changed from here. */
    data object OldComputer : ConfigState

    /** What the page was about is no longer on the computer. */
    data object Gone : ConfigState

    /** The computer did not give the page. [why]: null where it does not say. */
    data class Refused(val why: Say?) : ConfigState
}

/** A change that the computer did not take. What was typed for it is not lost: it is there again where the person goes on with it. */
data class NotTaken(val change: SettingChange, val why: Say)

@Immutable
data class ConfigActions(
    val back: () -> Unit = {},
    /** Goes on to another page. */
    val open: (page: String) -> Unit = {},
    val change: (setting: String, SettingChange) -> Unit = { _, _ -> },
    /** The page is to be read once more, or the computer to be tried. */
    val again: () -> Unit = {},
)

/** The page of the hooks among those of the computer's settings. The computer describes the others, and the app has this one itself. */
internal const val HOOKS = "hooks"

/** The first page with the way to the hooks behind that to the plugins, which bring most of them. [says]: how they stand, once that is known. */
internal fun ConfigState.withHooks(title: String, says: String?): ConfigState {
    if (this !is ConfigState.There || page.settings.any { it.id == HOOKS }) return this
    val hooks = Setting(HOOKS, Say(title, own = true), SettingKind.Further(HOOKS, says?.let { Say(it, own = true) }))
    val at = page.groups.indexOfFirst { group -> group.items.any { it.id == PLUGINS } }.takeIf { it >= 0 } ?: page.groups.lastIndex
    val groups =
        page.groups.mapIndexed { place, group ->
            if (place != at) return@mapIndexed group
            val behind = group.items.indexOfFirst { it.id == PLUGINS } + 1
            group.copy(items = group.items.toMutableList().apply { add(if (behind > 0) behind else size, hooks) })
        }
    return copy(page = page.copy(groups = groups))
}

private const val PLUGINS = "plugins"

internal val SettingsPage.settings: List<Setting> get() = groups.flatMap { it.items }

/** The setting as it is once [change] is made. */
internal fun SettingKind.after(change: SettingChange?): SettingKind = when {
    this is SettingKind.Switch && change is SettingChange.On -> copy(on = change.on)
    this is SettingKind.OneOf && change is SettingChange.Chosen -> copy(chosen = change.option)
    this is SettingKind.Number && change is SettingChange.Amount -> copy(value = change.value)
    this is SettingKind.Written && change is SettingChange.Text -> copy(text = change.text)
    this is SettingKind.Time && change is SettingChange.Text -> copy(at = change.text)
    this is SettingKind.Listed && change is SettingChange.Entries -> copy(entries = change.entries)
    this is SettingKind.AModel && change is SettingChange.Model -> copy(chosen = change.choice)
    else -> this
}

/** What is asked before [change] is made, if anything is. */
internal fun Setting.asksFor(change: SettingChange) = asks?.takeIf {
    it.to == null ||
        it.to ==
        when (change) {
            is SettingChange.On -> onOff(change.on)
            is SettingChange.Chosen -> change.option
            else -> null
        }
}

private fun onOff(on: Boolean) = if (on) "on" else "off"

/** The text that holds: the usual one where nothing is written. */
internal val SettingKind.Written.holds: String get() = text.ifEmpty { usual.orEmpty() }

/**
 * What a person has filled in on a page that is a form ([SettingsPage.draft]). All of it stays on the phone until it is sent. A field is text for
 * the computer: a switch is `on` or `off`, a choice the id of its option. A list and a model are none.
 */
@Stable
internal class Form(private val page: SettingsPage, val written: Map<String, TextFieldState>, private val chosen: SnapshotStateMap<String, String>) {
    /** All fields, also those that nobody has touched. */
    val fields: Map<String, String> get() = page.settings.mapNotNull { one -> field(one.id, now(one))?.let { one.id to it } }.toMap()

    val touched: Boolean get() = page.settings.any { field(it.id, now(it)) != given(it.kind) }

    private fun field(id: String, kind: SettingKind) = if (kind is SettingKind.Written) written[id]?.text?.toString() ?: kind.text else given(kind)

    /** The setting as it is filled in. */
    fun now(setting: Setting): SettingKind {
        val said = chosen[setting.id]
        return when (val kind = setting.kind) {
            is SettingKind.Switch -> if (said == null) kind else kind.copy(on = said == onOff(true))
            is SettingKind.OneOf -> if (said == null) kind else kind.copy(chosen = said)
            is SettingKind.Number -> if (said == null) kind else kind.copy(value = said.toLong())
            is SettingKind.Written -> kind.copy(text = written[setting.id]?.text?.toString() ?: kind.text)
            else -> kind
        }
    }

    fun take(setting: Setting, change: SettingChange) {
        if (change is SettingChange.Text) {
            written[setting.id]?.setTextAndPlaceCursorAtEnd(change.text)
        } else {
            given(setting.kind.after(change))?.let {
                chosen[setting.id] =
                    it
            }
        }
    }

    companion object {
        /** Whether [kind] can be filled in on a form. */
        fun has(kind: SettingKind): Boolean = kind !is SettingKind.Listed && kind !is SettingKind.AModel

        private fun given(kind: SettingKind): String? = when (kind) {
            is SettingKind.Switch -> onOff(kind.on)
            is SettingKind.OneOf -> kind.chosen
            is SettingKind.Number -> "${kind.value}"
            is SettingKind.Written -> kind.text
            else -> null
        }
    }
}

/** The form of [page]; null where each change goes to the computer as it is made. */
@Composable
internal fun rememberForm(page: SettingsPage): Form? {
    if (!page.draft) return null
    val written =
        page.settings.mapNotNull { one ->
            (one.kind as? SettingKind.Written)?.let { kind -> key(one.id) { one.id to rememberTextFieldState(kind.text) } }
        }
    val chosen =
        rememberSaveable(
            saver =
                mapSaver({ it.toMap() }, { saved ->
                    mutableStateMapOf<String, String>().apply {
                        saved.forEach { (id, said) ->
                            put(id, "$said")
                        }
                    }
                }),
        ) {
            mutableStateMapOf()
        }
    return Form(page, written.toMap(), chosen)
}
