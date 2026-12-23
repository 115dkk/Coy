package dev.dkk115.coy.core

/** The edits do not fit the list they are for: from here on it would show something else than the core means. */
internal class WrongList(what: String) : IllegalStateException(what)

/** Takes [remove] entries out at [at] and puts [insert] in their place. */
internal fun <T> MutableList<T>.splice(at: Int, remove: Int, insert: List<T>) {
    if (at < 0 || remove < 0 || at + remove > size) throw WrongList("$remove at $at of $size")
    subList(at, at + remove).clear()
    addAll(at, insert)
}

/** Puts [item] in the place of the entry at [at], which has to be the same one saying something else. */
internal fun <T> MutableList<T>.replace(at: Int, item: T, id: (T) -> String) {
    val before = getOrNull(at) ?: throw WrongList("entry $at of $size")
    if (id(before) != id(item)) throw WrongList("entry $at is another one")
    this[at] = item
}

/** An entry that is there twice says that edits were lost or made twice, also when each of them fitted. */
internal fun <T> List<T>.onlyOnce(id: (T) -> String): List<T> = also {
    val seen = HashSet<String>(size * 2)
    forEach { if (!seen.add(id(it))) throw WrongList("an entry is there twice") }
}

internal fun UInt.place(): Int = if (this > Int.MAX_VALUE.toUInt()) Int.MAX_VALUE else toInt()
