package dev.dkk115.coy.model

/** Where one can begin to look for a folder of a computer. [name]: the one that a drive was given, or none. */
data class FolderPlace(val kind: Kind, val path: String, val name: String) {
    enum class Kind { Home, Desktop, Documents, Downloads, Drive }
}

/** A folder of a computer and the folders in it. [parent]: null at the root of a drive. [hasMore]: there are more than are listed here. */
data class FolderView(val path: String, val name: String, val parent: String?, val inside: List<Inside>, val hasMore: Boolean = false) {
    data class Inside(val name: String, val path: String, val isRepository: Boolean = false)
}

enum class FolderTrouble {
    /** The computer's Coy does not show its folders yet. */
    OldComputer,

    Gone,

    /** The computer does not let Coy look into it. */
    Denied,

    /** A new folder cannot have this name: something of the name is there already, or no folder can be called so. */
    Taken,
    BadName,

    /** The computer does not let Coy make a folder there. */
    Unwritable,

    Away,

    Failed,
}

class FolderException(val why: FolderTrouble) : Exception(why.name)

/**
 * The way through the folders of a computer. The folder that the person is in is [at]; [START] stands for the one that the computer begins with. Those
 * that they came through lie behind it, and going back leads through them.
 */
class FolderWay(steps: List<String>) {
    val steps: List<String> = steps.ifEmpty { listOf(START) }

    val at get() = steps.last()
    val hasBefore get() = steps.size > 1

    fun into(path: String) = if (path == at) this else FolderWay(steps.takeLast(MANY) + path)

    fun back() = if (hasBefore) FolderWay(steps.dropLast(1)) else this

    companion object {
        const val START = ""

        /** Nobody goes back farther than that, and what the system keeps for an app that it ends has to stay small. */
        private const val MANY = 100
    }
}
