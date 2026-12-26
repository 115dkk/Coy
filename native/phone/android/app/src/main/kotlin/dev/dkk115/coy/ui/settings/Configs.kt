package dev.dkk115.coy.ui.settings

import dev.dkk115.coy.core.Cores
import dev.dkk115.coy.model.Say
import dev.dkk115.coy.model.SettingChange
import dev.dkk115.coy.model.SettingKind
import dev.dkk115.coy.model.SettingsAnswer
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/**
 * The pages of the computers' settings that the person has open, and the changes that are on their way there. It outlives the screens: a
 * change arrives although the person has gone back meanwhile, and the page that they go back to is there at once.
 *
 * All of it is on the main thread, as [scope] is.
 */
class Configs(private val scope: CoroutineScope, private val cores: Cores) {
    private data class Key(val computer: String, val page: String)

    private class One {
        val state = MutableStateFlow<ConfigState>(ConfigState.Loading)

        /** What is asked about a page goes one after the other: a switch that is turned twice ends as the person has left it. */
        val turn = Mutex()

        fun there(change: (ConfigState.There) -> ConfigState) = state.update { if (it is ConfigState.There) change(it) else it }

        fun refuses(setting: String, change: SettingChange, why: Say) = there { it.refuses(setting, change, why) }
    }

    private val all = HashMap<Key, One>()

    private fun one(key: Key) = all.getOrPut(key) { One() }

    fun state(computer: String, page: String): StateFlow<ConfigState> = one(Key(computer, page)).state.asStateFlow()

    /** What a page is called where it is opened from, for as long as it has not come itself. */
    fun title(computer: String, page: String): Say? = all.filterKeys { it.computer == computer }.values.firstNotNullOfOrNull { one ->
        (one.state.value as? ConfigState.There)?.page?.settings?.find { (it.kind as? SettingKind.Further)?.page == page }?.title
    }

    /** The person goes on to a page. What was known of it may be about something else by now, unless changes are on their way from it. */
    fun opens(computer: String, page: String) {
        val key = Key(computer, page)
        if (all[key]?.turn?.isLocked != true) all.remove(key)
    }

    /** Has the computer tell the page once more. What is there of it stays until then. */
    fun read(computer: String, page: String) {
        val one = one(Key(computer, page))
        one.state.update { it as? ConfigState.There ?: ConfigState.Loading }
        scope.launch { one.turn.withLock { one.reads(computer, page) } }
    }

    private suspend fun One.reads(computer: String, page: String) {
        when (val answer = cores.settings(computer, page)) {
            is SettingsAnswer.There -> state.update { (it as? ConfigState.There)?.copy(page = answer.page) ?: ConfigState.There(answer.page) }

            SettingsAnswer.OldComputer -> state.value = ConfigState.OldComputer

            SettingsAnswer.Gone -> state.value = ConfigState.Gone

            is SettingsAnswer.Refused -> state.value = ConfigState.Refused(answer.why)

            // That the computer is away is told beside the page, which is read again once it is back.
            is SettingsAnswer.Failed -> if (!answer.away) state.update { it as? ConfigState.There ?: ConfigState.Refused(null) }
        }
    }

    /** Makes a [change]. [moved] is told the page that the person is on then, when this one is no longer there or, a form, has done its work. */
    fun change(computer: String, page: String, setting: String, change: SettingChange, moved: (String) -> Unit) {
        val key = Key(computer, page)
        val one = one(key)
        one.there { it.sends(setting, change) }
        scope.launch {
            one.turn.withLock {
                when (val answer = cores.set(computer, page, setting, change)) {
                    is SettingsAnswer.There -> {
                        if (answer.page.id == page) {
                            one.there { it.took(setting, change, answer.page) }
                        } else {
                            one(Key(computer, answer.page.id)).state.value = ConfigState.There(answer.page)
                            all.remove(key)
                            moved(answer.page.id)
                        }
                    }

                    is SettingsAnswer.Refused -> {
                        one.refuses(setting, change, answer.why)
                    }

                    SettingsAnswer.Gone, SettingsAnswer.OldComputer -> {
                        one.refuses(setting, change, NOT_SAVED)
                    }

                    is SettingsAnswer.Failed -> {
                        one.refuses(setting, change, if (answer.away) AWAY else NOT_SAVED)
                        if (answer.away) return@withLock
                    }
                }
                // Something may have become another there since the page was read, and a change without an answer may have been made all the same.
                if ((one.state.value as? ConfigState.There)?.refused?.containsKey(setting) == true) one.reads(computer, page)
            }
        }
    }

    /** The computer is not connected to any more. */
    fun forget(computer: String) {
        all.keys.removeAll { it.computer == computer }
    }

    private companion object {
        val NOT_SAVED = Say("The setting could not be saved.")
        val AWAY = Say("Not connected")
    }
}
