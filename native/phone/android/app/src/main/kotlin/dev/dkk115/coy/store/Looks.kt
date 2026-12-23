package dev.dkk115.coy.store

import android.app.UiModeManager
import android.content.Context
import androidx.core.content.edit
import dev.dkk115.coy.ui.theme.Look
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** How the person wants the app to look. */
class Looks(private val context: Context) {
    private val kept = context.getSharedPreferences("look", Context.MODE_PRIVATE)
    private val now =
        MutableStateFlow(
            Look(
                theme = Look.Theme.entries.find { it.name == kept.getString("theme", null) } ?: Look.Theme.System,
                textScale = kept.getFloat("text", 1f).coerceIn(Look.SCALES),
            ),
        )
    val state: StateFlow<Look> = now.asStateFlow()

    fun set(look: Look) {
        val before = now.value
        now.value = look
        kept.edit {
            putString("theme", look.theme.name)
            putFloat("text", look.textScale)
        }
        // The system draws the first picture of the app, before any of its code runs, and has to know as well.
        if (before.theme != look.theme) {
            context.getSystemService(UiModeManager::class.java).setApplicationNightMode(
                when (look.theme) {
                    Look.Theme.System -> UiModeManager.MODE_NIGHT_AUTO
                    Look.Theme.Light -> UiModeManager.MODE_NIGHT_NO
                    Look.Theme.Dark -> UiModeManager.MODE_NIGHT_YES
                },
            )
        }
    }
}
