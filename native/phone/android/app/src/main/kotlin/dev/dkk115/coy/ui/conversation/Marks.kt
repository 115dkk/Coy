package dev.dkk115.coy.ui.conversation

import androidx.compose.foundation.text.input.OutputTransformation
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.em
import dev.dkk115.coy.ui.theme.Tokens
import dev.dkk115.coy.ui.theme.Type

private fun Char.inOwn() = this in 'a'..'z' || this in '0'..'9' || this == '-'

private fun Char.inPart() = inName() || this == '.'

/** Where the name of a skill ends that begins at [at], as the computer reads it (`skill_select.rs`): one of a plugin has its name before a colon. */
private fun nameEnd(text: CharSequence, at: Int): Int? {
    fun partEnd(from: Int) = (from until text.length).firstOrNull { !text[it].inPart() } ?: text.length
    var end = partEnd(at)
    val first = end
    while (text.getOrNull(end) == ':' && text.getOrNull(end + 1)?.inPart() == true) end = partEnd(end + 1)
    if (end == first) {
        end = (at until text.length).firstOrNull { !text[it].inOwn() } ?: text.length
    } else {
        // It ends the sentence.
        while (text[end - 1] == '.') end--
    }
    return end.takeIf { it > at && text.getOrNull(it)?.inName() != true }
}

/** Where [text] calls one of the [skills] after a dollar sign, or begins with a command: of the app ([own]), or of a plugin among the skills. */
internal fun marksIn(text: CharSequence, skills: Collection<String>, own: Boolean): List<IntRange> = buildList {
    val begins = text.indexOfFirst { !it.isWhitespace() }
    if (begins < 0) return@buildList
    if (text[begins] == '/') {
        val ends = (begins until text.length).firstOrNull { text[it].isWhitespace() } ?: text.length
        val ofAPlugin = text.substring(begins + 1, ends).let { ':' in it && it in skills }
        if (ofAPlugin || (own && commandIn(text) is Given.Known)) add(begins until ends)
    }
    var at = text.indexOf(SKILL_SIGN)
    while (at >= 0) {
        val end = if (opens(text.getOrNull(at - 1))) nameEnd(text, at + 1) else null
        if (end != null && text.substring(at + 1, end) in skills && !inCode(text, at)) add(at until end)
        at = text.indexOf(SKILL_SIGN, end ?: (at + 1))
    }
}

/** How a text is shown: without the [hidden] signs, in these [styles]. All ranges are those of the text itself. */
private class Dress(val hidden: List<IntRange>, private val styles: List<Pair<IntRange, SpanStyle>>) {
    private fun moved(at: Int) = at - hidden.sumOf { (minOf(at, it.last + 1) - it.first).coerceAtLeast(0) }

    /** Each style with where it begins and ends in what is read. */
    fun show(style: (SpanStyle, Int, Int) -> Unit) = styles.forEach { (range, look) ->
        val (from, to) = moved(range.first) to moved(range.last + 1)
        if (from < to) style(look, from, to)
    }
}

/** Names that mean something have a colour of their own, and Markdown has its form. Its signs are faint, and only there beside the cursor. */
private fun dress(text: CharSequence, called: List<IntRange>, cursor: TextRange?, colors: Tokens): Dress {
    val marks = typedMarks(text)
    val (shown, folded) = marks.partition { !it.kind.folds || (cursor != null && it.showsSigns(cursor.min, cursor.max)) }
    val faint = SpanStyle(color = colors.muted.copy(alpha = 0.6f))
    val styles =
        marks.map { it.inside to it.kind.form(colors) } +
            shown.flatMap { listOf(it.open to faint, it.close to faint) } +
            called.map { it to SpanStyle(color = colors.accent) }
    return Dress(folded.flatMap { listOf(it.open, it.close) }.sortedBy { it.first }, styles)
}

private fun TypedMark.Kind.form(colors: Tokens): SpanStyle = when (this) {
    TypedMark.Kind.Bold, TypedMark.Kind.Heading -> SpanStyle(fontWeight = FontWeight.Bold)
    TypedMark.Kind.Italic -> SpanStyle(fontStyle = FontStyle.Italic)
    TypedMark.Kind.Struck -> SpanStyle(textDecoration = TextDecoration.LineThrough)
    TypedMark.Kind.Code, TypedMark.Kind.Block -> SpanStyle(fontFamily = Type.mono, fontSize = CODE_SIZE.em, background = colors.plate)
}

/** For a field: the cursor counts while it has the [keys]. The text itself keeps every sign. */
internal fun dressed(names: Names?, keys: Keys, colors: Tokens) = OutputTransformation {
    val text = asCharSequence().toString()
    val dress = dress(text, marksIn(text, names?.words.orEmpty(), own = true), selection.takeIf { keys.here }, colors)
    // From the end on, so that what stands before keeps its place.
    dress.hidden.asReversed().forEach { replace(it.first, it.last + 1, "") }
    dress.show(::addStyle)
}

/** For a message that was sent, which called these [skills]. Nothing in it is a command of the app: those are given and not sent. */
internal fun dressed(text: String, skills: List<String>, colors: Tokens): AnnotatedString {
    val dress = dress(text, if (skills.isEmpty()) emptyList() else marksIn(text, skills, own = false), null, colors)
    return buildAnnotatedString {
        var at = 0
        dress.hidden.forEach {
            append(text, at, it.first)
            at = it.last + 1
        }
        append(text, at, text.length)
        dress.show(::addStyle)
    }
}
