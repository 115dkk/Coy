package dev.dkk115.coy.model

enum class Became { Added, Changed, Deleted, Renamed }

/** A file that has changed. [before]: what it was called then. [undone]: the person has taken the change back. */
data class ChangedFile(
    val path: String,
    val before: String?,
    val became: Became,
    val added: Int,
    val removed: Int,
    val binary: Boolean = false,
    val undone: Boolean = false,
) {
    /** Whether it is on the computer now: an undo takes an added one away and brings a deleted one back. */
    val isThere: Boolean get() = became != (if (undone) Became.Added else Became.Deleted)
}

/** What a turn changed. It is asked for by its [checkpoint], which a computer may not have kept. */
data class TurnChanges(val checkpoint: String?, val files: List<ChangedFile>, val canUndo: Boolean = false, val canReapply: Boolean = false)

/** What has changed in the project since its last commit. [leftOut]: how many files are not in the list. */
data class ProjectChanges(val branch: String?, val files: List<ChangedFile>, val leftOut: Int = 0)

sealed interface ChangesOf {
    val ref: SessionRef

    data class ATurn(override val ref: SessionRef, val checkpoint: String) : ChangesOf

    /** The project of the session, whoever has changed it. */
    data class AProject(override val ref: SessionRef) : ChangesOf
}

/**
 * What came of taking changes back, where something is to be said of it: one line, [why] it is so, and the files that were left alone with a
 * reason each. [done]: something was changed. [note]: what the computer could not follow, beside the files that it names.
 */
data class UndoTold(val done: Boolean, val says: Say? = null, val why: Say? = null, val files: List<Pair<String, Say?>> = emptyList(), val note: Say? = null)
