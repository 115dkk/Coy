package dev.dkk115.coy.store

import dev.dkk115.coy.core.Cores
import dev.dkk115.coy.core.RefusedException
import dev.dkk115.coy.model.FoundTask
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.Shelf
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/** What was found at the computers that are there. */
data class Findings(
    /** What was asked for in the conversations; null before anybody has asked. */
    val words: String? = null,
    val asking: Boolean = false,
    val said: List<FoundTask> = emptyList(),
    /** The computers that could not look, by their ids. */
    val silent: Set<String> = emptySet(),
    val archived: List<FoundTask> = emptyList(),
    /** Archived tasks are being read. */
    val reading: Boolean = false,
    /** Where a computer has more of them. */
    val next: Map<String, String> = emptyMap(),
    /** Those that did not say which tasks are archived. */
    val shut: Set<String> = emptySet(),
    /** The tasks whose titles are known, archived ones among them; more come while [listing]. */
    val every: List<FoundTask> = emptyList(),
    val listing: Boolean = false,
    /** One that did not come back from the archive. */
    val kept: SessionRef? = null,
)

/** Looks for tasks at all computers that are there. */
class Finder(private val cores: Cores, private val scope: CoroutineScope) {
    private val found = MutableStateFlow(Findings())
    val all: StateFlow<Findings> = found.asStateFlow()
    private var asking: Job? = null
    private var reading: Job? = null
    private var listing: Job? = null
    private var visit: String? = null

    /** The page is opened for the [visit] of this name: what is archived is read anew. Whoever comes back to it finds it as it was. */
    fun open(visit: String) {
        if (visit == this.visit) return
        this.visit = visit
        asking?.cancel()
        reading?.cancel()
        listing?.cancel()
        listing = null
        found.value = Findings()
        read(cores.computers.value.filter { it.there }.associate { it.id to null })
    }

    /**
     * Somebody types: the lists of the computers hold only the first of their tasks, and the titles of all the others are read now, once for
     * a visit and part by part.
     */
    fun list() {
        if (listing != null) return
        found.update { it.copy(listing = true) }
        listing =
            scope.launch {
                each(cores.computers.value.filter { it.there }.map { it.id }) { id ->
                    var next: String? = null
                    do {
                        val part = cores.every(id, next)
                        found.update { now -> now.copy(every = now.every + part.tasks) }
                        next = part.next
                    } while (next != null)
                }
                found.update { it.copy(listing = false) }
            }
    }

    /** Archived tasks from before those that are shown. */
    fun more() {
        if (!found.value.reading) read(found.value.next)
    }

    private fun read(from: Map<String, String?>) {
        if (from.isEmpty()) return
        found.update { it.copy(reading = true) }
        reading =
            scope.launch {
                val shelves = each(from.keys) { cores.archived(it, from[it]) }
                found.update { now ->
                    val got = shelves.filterValues { it != null }.mapValues { it.value as Shelf }
                    val tasks = (now.archived + got.values.flatMap { it.tasks }).distinctBy { it.ref }.sortedByDescending { it.activeAt }
                    val next = now.next - from.keys + got.mapNotNull { (id, shelf) -> shelf.next?.let { id to it } }
                    now.copy(archived = tasks, reading = false, next = next, shut = now.shut + shelves.filterValues { it == null }.keys)
                }
            }
    }

    /** Asks for conversations in which [words] were said. */
    fun ask(words: String) {
        asking?.cancel()
        val ids = cores.computers.value.filter { it.there }.map { it.id }
        if (words.isBlank() || ids.isEmpty()) return forget()
        found.update { it.copy(words = words, asking = true, said = emptyList(), silent = emptySet()) }
        asking =
            scope.launch {
                val answers = each(ids) { cores.search(it, words) }
                val silent = answers.filterValues { it == null }.keys
                // Each computer has the best first, and none knows how good those of another are.
                found.update { it.copy(asking = false, said = turnByTurn(answers.values.filterNotNull()), silent = silent) }
            }
    }

    /** Other words are typed: what was found for the ones before says nothing of them. */
    fun forget() {
        asking?.cancel()
        found.update { it.copy(words = null, asking = false, said = emptyList(), silent = emptySet()) }
    }

    /** Takes a task out of the archive, and says so to [then] once it is back in the list. */
    fun back(ref: SessionRef, then: () -> Unit = {}) {
        found.update { it.copy(kept = null) }
        scope.launch {
            try {
                cores.unarchive(ref)
                found.update { now ->
                    fun List<FoundTask>.back() = map { if (it.ref == ref) it.copy(archived = false) else it }
                    now.copy(archived = now.archived.filter { it.ref != ref }, said = now.said.back(), every = now.every.back())
                }
                then()
            } catch (_: RefusedException) {
                found.update { it.copy(kept = ref) }
            }
        }
    }

    private suspend fun <T : Any> each(ids: Collection<String>, ask: suspend (String) -> T): Map<String, T?> = coroutineScope {
        ids
            .map { id ->
                async {
                    try {
                        id to ask(id)
                    } catch (_: RefusedException) {
                        id to null
                    }
                }
            }.awaitAll()
            .toMap()
    }
}

/** The first of each, then the second of each, and so on. */
internal fun <T> turnByTurn(all: Collection<List<T>>): List<T> =
    (0 until (all.maxOfOrNull { it.size } ?: 0)).flatMap { at -> all.mapNotNull { it.getOrNull(at) } }
