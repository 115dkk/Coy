package dev.dkk115.coy.model

/**
 * Words on a page of the computer's settings. [text] is a key of the desktop's catalogs with [given] in its places, or, with [own], a name
 * or what a person wrote, which is shown as it is.
 */
data class Say(val text: String, val given: Map<String, String> = emptyMap(), val own: Boolean = false)

/** A page of the computer's settings, as the computer's own window has it (ADR 0042). [id] names it, "" is the first one. */
data class SettingsPage(val id: String, val title: Say, val groups: List<SettingsGroup>, val draft: Boolean = false)

data class SettingsGroup(val title: Say?, val items: List<Setting>, val under: Say? = null)

/** [asks]: what a person confirms first. */
data class Setting(val id: String, val title: Say, val kind: SettingKind, val under: Say? = null, val enabled: Boolean = true, val asks: Confirms? = null)

/** [to]: only the change to this option (or "on", "off" of a switch) is asked about; null for every one. */
data class Confirms(val title: Say, val what: Say, val button: Say, val danger: Boolean = false, val to: String? = null)

sealed interface SettingKind {
    data class Switch(val on: Boolean) : SettingKind

    data class OneOf(val chosen: String?, val options: List<SettingOption>) : SettingKind

    data class Number(val value: Long, val least: Long, val most: Long) : SettingKind

    /** Text that a person writes. [lines]: more than one. [usual]: what holds when nothing is written, to go back to. */
    data class Written(val text: String, val lines: Boolean, val hint: Say? = null, val usual: String? = null, val code: Boolean = false) : SettingKind

    /** A time of day as the computer writes it, `22:00`. Its change is a [SettingChange.Text]. */
    data class Time(val at: String) : SettingKind

    /** A list that a person keeps. [second]: each entry has a second field with this name, which may stay empty. */
    data class Listed(val entries: List<Entry>, val first: Say, val second: Say? = null, val code: Boolean = false) : SettingKind

    /** [none]: what it is called when no model of its own is chosen; null where one has to be. */
    data class AModel(val chosen: ModelChoice?, val none: Say?) : SettingKind

    data class Further(val page: String, val says: Say? = null) : SettingKind

    data class Shown(val says: Say) : SettingKind

    data class Press(val danger: Boolean = false) : SettingKind
}

data class SettingOption(val id: String, val title: Say, val under: Say? = null)

data class Entry(val first: String, val second: String = "")

sealed interface SettingChange {
    data class On(val on: Boolean) : SettingChange

    data class Chosen(val option: String) : SettingChange

    data class Amount(val value: Long) : SettingChange

    data class Text(val text: String) : SettingChange

    data class Entries(val entries: List<Entry>) : SettingChange

    data class Model(val choice: ModelChoice?) : SettingChange

    data class Filled(val fields: Map<String, String>) : SettingChange

    data object Pressed : SettingChange
}
