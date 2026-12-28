package dev.dkk115.coy.model

/** A task that was looked for: one that was archived, or one in which the words were said. */
data class FoundTask(
    val ref: SessionRef,
    val title: String,
    /** The beginning of its first message; empty when that is the title already. */
    val begins: String,
    val folder: String?,
    val activeAt: Long,
    val archived: Boolean,
    val passage: Passage? = null,
)

/** Where it was said, in one line. */
data class Passage(val text: String, val byPerson: Boolean)

/** A part of the tasks of a computer. [next] leads to those before them. */
data class Shelf(val tasks: List<FoundTask>, val next: String?)
