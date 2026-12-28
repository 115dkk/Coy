package dev.dkk115.coy.store

import dev.dkk115.coy.core.Cores
import dev.dkk115.coy.core.RefusedException
import dev.dkk115.coy.model.SessionRef
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/** A conversation that the person has archived just now, for as long as it can be brought back with one press. */
data class Archived(val ref: SessionRef, val title: String, val state: State = State.Done) {
    enum class State {
        /** It has left the list. */
        Done,

        /** The computer did not archive it. */
        Refused,

        /** It is on its way back. */
        Returning,

        /** The computer did not bring it back. */
        Kept,
    }
}

/** Archives conversations and brings the last one back. */
class PutAway(private val cores: Cores, private val scope: CoroutineScope) {
    private val latest = MutableStateFlow<Archived?>(null)
    val last: StateFlow<Archived?> = latest.asStateFlow()

    /** The list leaves it out at once, and shows it again should the computer refuse. */
    fun archive(ref: SessionRef, title: String) {
        latest.value = Archived(ref, title)
        tried(ref, Archived.State.Refused) { cores.archive(ref) }
    }

    fun back() {
        val one = latest.value ?: return
        if (one.state == Archived.State.Returning) return
        latest.value = one.copy(state = Archived.State.Returning)
        tried(one.ref, Archived.State.Kept) {
            cores.unarchive(one.ref)
            latest.update { it.takeIf { now -> now?.ref != one.ref } }
        }
    }

    /** The person has seen it. */
    fun seen() = latest.update { it.takeIf { now -> now?.state == Archived.State.Returning } }

    private fun tried(ref: SessionRef, otherwise: Archived.State, what: suspend () -> Unit) {
        scope.launch {
            try {
                what()
            } catch (_: RefusedException) {
                // Another one may have been archived since.
                latest.update { if (it?.ref == ref) it.copy(state = otherwise) else it }
            }
        }
    }
}
