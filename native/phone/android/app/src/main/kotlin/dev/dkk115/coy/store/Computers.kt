package dev.dkk115.coy.store

import android.content.SharedPreferences
import androidx.core.content.edit
import dev.dkk115.coy.core.Book
import dev.dkk115.coy.core.BookTrouble
import dev.dkk115.coy.core.Cores
import dev.dkk115.coy.core.Paired
import dev.dkk115.coy.core.ReachFailure
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/** The computers that the person has connected: read once at the start, connected to from then on, and changed from the settings. */
class Computers(
    private val book: Book,
    private val cores: Cores,
    private val kept: SharedPreferences,
    private val scope: CoroutineScope,
    private val note: (String) -> Unit = {},
) {
    private val known = MutableStateFlow<Map<String, Paired>>(emptyMap())

    /** By their ids. */
    val all: StateFlow<Map<String, Paired>> = known.asStateFlow()

    private val wrong = MutableStateFlow(BookTrouble.entries.find { it.name == kept.getString(TROUBLE, null) })

    /** What the person has not been told yet of the file of the computers. */
    val trouble: StateFlow<BookTrouble?> = wrong.asStateFlow()

    private val ready = CompletableDeferred<Unit>()

    private val read = MutableStateFlow(false)

    /** The file was read: no computer means that there is none. */
    val opened: StateFlow<Boolean> = read.asStateFlow()

    fun start() {
        scope.launch {
            val trouble = book.open()
            // The damaged file is moved away by the first start that finds it, and the person has to hear of it all the same.
            if (trouble != null) kept.edit { putString(TROUBLE, trouble.name) }
            // The other two are looked at anew with each start.
            if (trouble == null && wrong.value != BookTrouble.Damaged) forgetTrouble()
            if (trouble != null) wrong.value = trouble
            list().forEach { one ->
                known.update { it + (one.id to one) }
                cores.add(one.id, one.name, one.lastOnline, local = true, way = book.way(one))
            }
            read.value = true
            ready.complete(Unit)
        }
    }

    /** Comes back once all computers are known: the app may have been started for a button in a notification. */
    suspend fun started() = ready.await()

    /** The person has read what was wrong. */
    fun forgetTrouble() {
        wrong.value = null
        kept.edit { remove(TROUBLE) }
    }

    /** A computer was connected, for the first time or once more. */
    fun paired(one: Paired) {
        known.update { it + (one.id to one) }
        cores.add(one.id, one.name, local = true, way = book.way(one), anew = true)
    }

    /** An empty name goes back to the computer's own. */
    fun rename(id: String, name: String) = changing {
        book.rename(id, name.trim())
        val one = list().find { it.id == id } ?: return@changing
        known.update { it + (id to one) }
        cores.rename(id, one.name)
    }

    /** Forgets a computer. It is not told: whoever wants the phone out removes it there. */
    fun remove(id: String) {
        known.update { it - id }
        cores.remove(id)
        changing { book.remove(id) }
    }

    private suspend fun list(): List<Paired> = try {
        book.list()
    } catch (failure: ReachFailure) {
        note("the computers cannot be read: $failure")
        emptyList()
    }

    private fun changing(work: suspend () -> Unit) {
        scope.launch {
            try {
                work()
            } catch (failure: ReachFailure) {
                note("the computers cannot be changed: $failure")
            }
        }
    }

    private companion object {
        const val TROUBLE = "trouble"
    }
}
