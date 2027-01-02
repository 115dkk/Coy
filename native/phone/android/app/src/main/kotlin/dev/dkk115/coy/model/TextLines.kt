package dev.dkk115.coy.model

import dev.dkk115.coy.markdown.Highlight
import dev.dkk115.coy.markdown.Inked

/** A line of a text, or a piece of one that is too long to be laid out at once. [number]: that of its line, from 1. [starts]: the line begins here. */
data class LinePiece(val number: Int, val starts: Boolean, val text: String, val inks: List<Inked> = emptyList())

/**
 * A text that comes in parts, as the lines of a list. A part ends anywhere, also within a line: that one is cut anew with what comes, and what
 * was cut before it stays. [name]: the file's, which says what language it is in.
 */
class TextLines(name: String) {
    private val language = name.substringAfterLast('.').lowercase()

    /** The line that is not closed yet. */
    private var open = ""

    /** How many are closed, and the pieces of those. */
    private var closed = 0
    private val cut = ArrayList<LinePiece>()
    private val all = StringBuilder()

    /** As it is in the file. */
    val text: String get() = all.toString()
    val length: Int get() = all.length

    var pieces: List<LinePiece> = emptyList()
        private set

    /** How long the longest line is so far. */
    var longest = 0
        private set

    fun add(part: String): List<LinePiece> {
        all.append(part)
        val whole = open + part
        val end = whole.lastIndexOf('\n') + 1
        open = whole.substring(end)
        val inks = Inks(shown(whole), language)
        var at = 0
        var place = 0
        while (at < end) {
            val next = whole.indexOf('\n', at)
            val line = shown(whole.substring(at, next).removeSuffix("\r"))
            line(line, ++closed, inks, place, cut)
            place += shown(whole.substring(at, next)).length + 1
            at = next + 1
        }
        val rest = ArrayList<LinePiece>()
        // What ends with the last line has no empty one after it.
        if (open.isNotEmpty()) line(shown(open.removeSuffix("\r")), closed + 1, inks, place, rest)
        pieces = cut + rest
        return pieces
    }

    private fun line(line: String, number: Int, inks: Inks, place: Int, to: MutableList<LinePiece>) {
        longest = maxOf(longest, line.length)
        var from = 0
        do {
            var until = minOf(from + MOST, line.length)
            if (until < line.length && line[until - 1].isHighSurrogate()) until--
            to += LinePiece(number, from == 0, line.substring(from, until), inks.within(place + from, place + until))
            from = until
        } while (from < line.length)
    }

    private companion object {
        /** So much of a line is laid out at once: some twenty rows of a phone. */
        const val MOST = 1_000

        /** Android puts the stops of a tab a few points apart, and the depth of a line could not be seen. */
        fun shown(text: String) = text.replace("\t", "    ")
    }
}

/** The colours of a text, for its lines one after the other. */
private class Inks(text: String, language: String) {
    private val all = Highlight.of(text, language)
    private var at = 0

    /** Those between two places, counted from the first of them. The places never go back. */
    fun within(from: Int, to: Int): List<Inked> {
        while (at < all.size && all[at].to <= from) at++
        if (at == all.size || all[at].from >= to) return emptyList()
        return all.subList(at, all.size).takeWhile { it.from < to }.map { (begins, ends, ink) ->
            Inked(maxOf(begins, from) - from, minOf(ends, to) - from, ink)
        }
    }
}

/** Where a line stands among the pieces; where the text has fewer lines, its last piece. */
fun List<LinePiece>.indexOfLine(number: Int): Int = binarySearch {
    if (it.number != number) {
        it.number.compareTo(number)
    } else if (it.starts) {
        0
    } else {
        1
    }
}.let { if (it >= 0) it else lastIndex }
