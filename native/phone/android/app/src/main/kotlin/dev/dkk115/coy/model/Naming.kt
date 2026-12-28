package dev.dkk115.coy.model

/** Where a message goes, which decides what it can name. */
sealed interface Here {
    data class InSession(val id: String) : Here

    /** A new task in this folder; none: without a project. */
    data class NewTask(val folder: String?) : Here
}

/** A skill as a message names it, without the sign before it. [about]: what it does, for Coy's own a key of the catalogs. */
data class SkillName(val name: String, val about: String, val plugin: String?)
