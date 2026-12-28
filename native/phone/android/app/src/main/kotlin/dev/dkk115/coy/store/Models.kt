package dev.dkk115.coy.store

import android.content.SharedPreferences
import androidx.core.content.edit
import dev.dkk115.coy.core.Cores
import dev.dkk115.coy.core.RefusedException
import dev.dkk115.coy.model.ModelChoice
import dev.dkk115.coy.model.ModelsRead
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import org.json.JSONException
import org.json.JSONObject

/** What is known of the models of a computer. */
data class ModelsThere(
    val models: ModelsRead = ModelsRead.Reading,
    /** The one that it takes for a new task when nobody chooses. */
    val usual: ModelChoice? = null,
    /** Whether a new task starts with ultracode there; null where that is not known. */
    val ultracode: Boolean? = null,
)

/**
 * The models of the computers, and the one that the person chose last for new tasks on each: the next task begins on it too, until they
 * choose another or leave it to the computer. What a computer has is asked for by whoever shows it, and stays known meanwhile.
 *
 * All of it is on the main thread, as [scope] is.
 */
class Models(private val kept: SharedPreferences, private val cores: Cores, private val scope: CoroutineScope) {
    private val there = MutableStateFlow<Map<String, ModelsThere>>(emptyMap())
    private val picked = MutableStateFlow(kept.all.mapNotNull { (computer, value) -> (value as? String)?.choice()?.let { computer to it } }.toMap())
    private val asked = HashSet<String>()

    /** By the computers' ids. */
    val all: StateFlow<Map<String, ModelsThere>> = there.asStateFlow()

    /** What the person chose for new tasks, by the computers' ids. */
    val chosen: StateFlow<Map<String, ModelChoice>> = picked.asStateFlow()

    /** Asks a computer what it has. What was known before holds until it answers, and also when it does not. */
    fun look(computer: String) {
        if (!asked.add(computer)) return
        scope.launch {
            try {
                val before = there.value[computer] ?: ModelsThere()
                if (before.models == ModelsRead.Failed) set(computer) { copy(models = ModelsRead.Reading) }
                // Which one a task begins on is known much sooner than all that there are.
                answer { cores.newTaskModel(computer) }?.let { set(computer) { copy(usual = it.value) } }
                answer { cores.newTaskUltracode(computer) }?.let { set(computer) { copy(ultracode = it.value) } }
                val models = answer { cores.models(computer) }
                set(computer) { copy(models = models?.let { ModelsRead.Known(it.value) } ?: this.models as? ModelsRead.Known ?: ModelsRead.Failed) }
            } finally {
                asked.remove(computer)
            }
        }
    }

    /** What new tasks on this computer begin on; null leaves it to the computer. */
    fun choose(computer: String, choice: ModelChoice?) {
        picked.update { if (choice == null) it - computer else it + (computer to choice) }
        kept.edit { if (choice == null) remove(computer) else putString(computer, choice.json().toString()) }
    }

    fun forget(computer: String) {
        there.update { it - computer }
        choose(computer, null)
    }

    private fun set(computer: String, how: ModelsThere.() -> ModelsThere) = there.update { it + (computer to (it[computer] ?: ModelsThere()).how()) }

    private class Answer<T>(val value: T)

    private suspend fun <T> answer(call: suspend () -> T): Answer<T>? = try {
        Answer(call())
    } catch (_: RefusedException) {
        null
    }
}

internal fun ModelChoice.json(): JSONObject = JSONObject().put("provider", provider).put("model", model).put("effort", effort)

internal fun JSONObject.modelChoice(): ModelChoice? {
    fun text(name: String) = if (isNull(name)) null else optString(name).ifEmpty { null }
    return ModelChoice(text("provider") ?: return null, text("model") ?: return null, text("effort"))
}

private fun String.choice(): ModelChoice? = try {
    JSONObject(this).modelChoice()
} catch (_: JSONException) {
    null
}
