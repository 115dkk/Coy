package dev.dkk115.coy.ui.conversation

/**
 * What is bold, in italics, struck through or code in a message while it is typed, and where its signs stand. The rule is that of the desktop
 * (`typed_marks.rs`), which says why it is stricter than Markdown; `typed_marks.json` there holds both to it. Between [open] and [close]
 * stand the words. A heading has no second sign, nor has a block that nobody has closed yet.
 */
internal data class TypedMark(val kind: Kind, val open: IntRange, val close: IntRange) {
    /** [folds]: its signs are hidden while the cursor is elsewhere. Those of the others begin a line, and stay. */
    enum class Kind(val folds: Boolean) { Bold(true), Italic(true), Struck(true), Code(true), Heading(false), Block(false) }

    val inside: IntRange get() = open.last + 1 until close.first

    /** Whether its signs are in sight while this is selected: the cursor, or an end of a selection, is in it or beside it. */
    fun showsSigns(from: Int, to: Int): Boolean = !kind.folds || (from <= close.last + 1 && open.first <= to)
}

/** A longer text is one that was pasted, and is shown as it is. */
private const val LONGEST = 20_000

/** The marks of a text, in the order in which they begin. */
internal fun typedMarks(text: CharSequence): List<TypedMark> {
    if (text.length > LONGEST || text.none { it in "*~`#" }) return emptyList()
    val marks = ArrayList<TypedMark>()
    var fence: Fence? = null
    var at = 0
    while (at < text.length) {
        val next = text.indexOf('\n', at).let { if (it < 0) text.length else it }
        val end = if (next > at && text[next - 1] == '\r') next - 1 else next
        val line = text.substring(at, end)
        val other = fenceOf(line)
        val open = fence
        when {
            open == null && other != null -> {
                fence = Fence(at until end, other.first, other.second)
            }

            open != null -> {
                if (other != null && other.first == open.sign && other.second >= open.length && line.trim().all { it == open.sign }) {
                    marks += TypedMark(TypedMark.Kind.Block, open.at, at until end)
                    fence = null
                }
            }

            else -> {
                val signs = line.indexOfFirst { it != '#' }
                if (signs in 1..6 && line[signs] == ' ' && line.substring(signs).isNotBlank()) {
                    marks += TypedMark(TypedMark.Kind.Heading, at until at + signs, end until end)
                }
                inLine(line, at, marks)
            }
        }
        at = next + 1
    }
    fence?.let { marks += TypedMark(TypedMark.Kind.Block, it.at, text.length until text.length) }
    return marks.sortedWith(compareBy({ it.open.first }, { -it.close.last }))
}

private class Fence(val at: IntRange, val sign: Char, val length: Int)

/** The sign of a fence and how many of it the line begins with. */
private fun fenceOf(line: String): Pair<Char, Int>? {
    val begins = line.trimStart(' ')
    val sign = begins.firstOrNull()?.takeIf { it == '`' || it == '~' } ?: return null
    val length = begins.takeWhile { it == sign }.length
    return (sign to length).takeIf { line.length - begins.length <= 3 && length >= 3 && '`' !in begins.substring(length) }
}

/** Some of one sign that stand together. [from] and [left] tell of those that nothing has taken yet. */
private class Run(val sign: Char, var from: Int, var left: Int, val opens: Boolean, val closes: Boolean)

private fun inLine(line: String, begins: Int, marks: MutableList<TypedMark>) {
    fun runAt(at: Int) = (at until line.length).firstOrNull { line[it] != line[at] }?.minus(at) ?: (line.length - at)

    fun partner(from: Int, length: Int): Int? {
        var next = line.indexOf('`', from)
        while (next >= 0) {
            val other = runAt(next)
            if (other == length) return next
            next = line.indexOf('`', next + other)
        }
        return null
    }
    val runs = ArrayList<Run>()
    var at = 0
    while (at < line.length) {
        val sign = line[at]
        val length = if (sign in "*~`") runAt(at) else 1
        when (sign) {
            '\\' -> {
                if (line.getOrNull(at + 1)?.isAsciiSign() == true) at++
            }

            '`' -> {
                val next = partner(at + length, length)
                if (next != null && line.substring(at + length, next).isNotBlank()) {
                    marks += TypedMark(TypedMark.Kind.Code, begins + at until begins + at + length, begins + next until begins + next + length)
                    at = next
                }
            }

            '*', '~' -> {
                val before = line.getOrNull(at - 1)
                val after = line.getOrNull(at + length)
                if (sign == '*' || length == 2) runs += Run(sign, at, length, mayOpen(before, after), mayClose(before, after))
            }
        }
        at += length
    }
    pair(runs, begins, marks)
}

private fun Char.isAsciiSign() = this in '!'..'~' && !isAsciiWord()

private fun Char.isAsciiWord() = this in 'a'..'z' || this in 'A'..'Z' || this in '0'..'9'

/** Something begins there, and no word in Latin letters goes on. */
private fun mayOpen(before: Char?, after: Char?): Boolean {
    val ahead = before == null || before.isWhitespace() || before.code > 127 || before in "([{\"'*~"
    return ahead && after != null && !after.isWhitespace() && (after.isAsciiWord() || after.code > 127 || after in "([{\"'`$@*~")
}

/** Something ends there, and no word in Latin letters goes on. */
private fun mayClose(before: Char?, after: Char?): Boolean =
    before != null && !before.isWhitespace() && (after == null || !(after.isAsciiWord() || after == '_'))

/** Finds the partner of each run that closes, the nearest first, as CommonMark does. */
private fun pair(runs: MutableList<Run>, begins: Int, marks: MutableList<TypedMark>) {
    var at = 0
    while (at < runs.size) {
        val closer = runs[at]
        val place =
            if (closer.closes && closer.left > 0) {
                (at - 1 downTo 0).firstOrNull {
                    runs[it].let { run ->
                        run.opens && run.left > 0 && run.sign == closer.sign &&
                            (run.left >= 2) == (closer.left >= 2)
                    }
                }
            } else {
                null
            }
        if (place == null) {
            at++
            continue
        }
        val opener = runs[place]
        val taken = if (closer.left >= 2) 2 else 1
        val kind =
            when {
                closer.sign == '~' -> TypedMark.Kind.Struck
                taken == 2 -> TypedMark.Kind.Bold
                else -> TypedMark.Kind.Italic
            }
        // The signs next to the words are those that go first.
        opener.left -= taken
        val open = begins + opener.from + opener.left
        val close = begins + closer.from
        closer.from += taken
        closer.left -= taken
        marks += TypedMark(kind, open until open + taken, close until close + taken)
        // What stands between them has no partner outside.
        runs.subList(place + 1, at).clear()
        at = place + 1
    }
}
