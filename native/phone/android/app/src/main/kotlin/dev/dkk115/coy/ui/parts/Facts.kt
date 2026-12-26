package dev.dkk115.coy.ui.parts

import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.Measurable
import androidx.compose.ui.layout.MeasureResult
import androidx.compose.ui.layout.MeasureScope
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.text
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.constrainHeight
import androidx.compose.ui.unit.constrainWidth
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.words.listed

/** Between two facts in a line: clearly more than between two words, so that nothing else has to stand there. It grows with the text. */
private val Between = 12.dp

/** Less than this is not left of a fact that is cut: then one behind it goes. */
private val Least = 48.dp

/** A fact of more letters than this is cut where there is no room for all. The shorter ones stand whole beside it. */
private const val LONG = 28

/** One of several facts of one thing: a version, a size, how long something took. */
@Immutable
data class Fact(
    val words: String,
    val ink: Color = Color.Unspecified,
    /** It is cut before another goes, however short it is: a name can be told by its beginning, and a number cannot. */
    val givesWay: Boolean = words.length > LONG,
    val weight: FontWeight? = null,
    /** What a screen reader says for it, where that is something else: `2/7` is a fraction to it. */
    val heard: String = words,
)

/** Those that are known. */
fun facts(vararg words: String?): List<Fact> = words.filterNotNull().filter { it.isNotEmpty() }.map { Fact(it) }

/**
 * Several facts beside each other. They stand apart by space alone, clearly more of it than between words, and by ink.
 *
 * In one line the long ones are cut where there is no room for all, and then whole ones go from the end: a cut end never hides the short ones
 * behind it. With more [lines] one that has no room any more goes on in the next line whole. A screen reader hears all of them as one phrase,
 * also what is cut.
 */
@Composable
fun Facts(
    facts: List<Fact>,
    modifier: Modifier = Modifier,
    color: Color = Color.Unspecified,
    style: TextStyle = LocalTextStyle.current,
    lines: Int = Int.MAX_VALUE,
) {
    if (facts.isEmpty()) return
    val cut = if (lines == Int.MAX_VALUE) TextOverflow.Clip else TextOverflow.Ellipsis
    val one = @Composable { fact: Fact, place: Modifier, look: TextStyle ->
        val ink = if (fact.ink == Color.Unspecified) color else fact.ink
        Text(fact.words, place, color = ink, fontWeight = fact.weight, style = look, maxLines = lines, overflow = cut)
    }
    val plain = facts.singleOrNull()?.takeIf { it.heard == it.words }
    if (plain != null) return one(plain, modifier, style)
    val heard = modifier.heardAs(facts)
    if (lines == 1) {
        val between = Between.withText()
        val least = Least.withText()
        // A time that goes on does not move what stands beside it.
        val even = style.copy(fontFeatureSettings = "tnum")
        Layout({ facts.forEach { one(it, Modifier, even) } }, heard) { texts, room ->
            val wide = texts.map { it.maxIntrinsicWidth(Constraints.Infinity) }
            val widths = fit(wide, facts.map { it.givesWay }, room.maxWidth, between.roundToPx(), least.roundToPx())
            beside(texts, widths, room, between.roundToPx())
        }
    } else {
        val gap = gap(style)
        BoxWithConstraints(heard) {
            val measurer = rememberTextMeasurer()
            val room = constraints.maxWidth
            val texts =
                remember(facts, style, gap, lines, room, measurer) {
                    facts.wrapped(gap, lines) { measurer.measure(it, style, constraints = Constraints(maxWidth = room)) }
                }
            Column { texts.forEach { (text, most) -> Text(text, color = color, style = style, maxLines = most, overflow = cut) } }
        }
    }
}

/**
 * Facts, and behind them a text that has no room in their line and goes on below from the edge: what was said last, behind the folder. It is
 * cut at the end of the last line.
 */
@Composable
fun FactsAndText(
    facts: List<Fact>,
    said: String,
    modifier: Modifier = Modifier,
    color: Color = Color.Unspecified,
    style: TextStyle = LocalTextStyle.current,
    lines: Int = Int.MAX_VALUE,
) {
    if (said.isEmpty()) return Facts(facts, modifier, color, style, lines)
    val gap = gap(style)
    val all = facts + Fact(said)
    val text = remember(all, gap) { all.running(gap) }
    Text(text, modifier.heardAs(all), color = color, style = style, maxLines = lines, overflow = TextOverflow.Ellipsis)
}

@Composable
private fun Modifier.heardAs(facts: List<Fact>): Modifier {
    val phrase = LocalResources.current.listed(facts.map { it.heard })
    return clearAndSetSemantics { text = AnnotatedString(phrase) }
}

/** Words and a fact behind them in one text, for where there is a text and nothing else, as on a button. */
@Composable
internal fun apart(words: String, fact: String, style: TextStyle): AnnotatedString {
    val gap = gap(style)
    return remember(words, fact, gap) { listOf(Fact(words), Fact(fact.replace(' ', '\u00a0'), weight = FontWeight.Normal)).running(gap) }
}

/** What a space has to be wider by to be as wide as the room between two facts. */
@Composable
@ReadOnlyComposable
private fun gap(style: TextStyle): TextUnit = with(LocalDensity.current) { (Between.withText() - style.fontSize.toDp() * SPACE).toSp() }

/** How wide a space is, of the size of the text. */
private const val SPACE = 0.25f

/** Facts as one text. The space between them takes no room at the end of a line. */
private fun List<Fact>.running(gap: TextUnit): AnnotatedString = buildAnnotatedString {
    forEachIndexed { at, fact ->
        if (at > 0) withStyle(SpanStyle(letterSpacing = gap)) { append(' ') }
        append(fact)
    }
}

private fun AnnotatedString.Builder.append(fact: Fact) = if (fact.ink == Color.Unspecified && fact.weight == null) {
    append(fact.words)
} else {
    withStyle(SpanStyle(color = fact.ink, fontWeight = fact.weight)) { append(fact.words) }
}

/** The texts that stand below each other, and how many of the [lines] each may take. [laid]: a text in the room that there is. */
private fun List<Fact>.wrapped(gap: TextUnit, lines: Int, laid: (AnnotatedString) -> TextLayoutResult): List<Pair<AnnotatedString, Int>> {
    val best = listOf(whole(gap, laid), running(gap)).find { laid(it).lineCount <= lines }
    if (best != null) return listOf(best to lines)
    // There is no room for all. Those that fit into a line together stay together.
    val rows = ArrayList<List<Fact>>()
    for (fact in this) {
        val beside = rows.lastOrNull()?.plus(fact)
        if (beside != null && laid(beside.running(gap)).lineCount == 1) rows[rows.lastIndex] = beside else rows += listOf(fact)
    }
    val texts = rows.map { it.running(gap) }
    return texts.zip(lowered(texts.map { laid(it).lineCount }, lines)).filter { (_, takes) -> takes > 0 }
}

/** One text in which a fact that has room in a line is not broken. A longer one begins behind the others, and the next one behind its end. */
private fun List<Fact>.whole(gap: TextUnit, laid: (AnnotatedString) -> TextLayoutResult): AnnotatedString {
    var text = take(1).running(gap)
    for (fact in drop(1)) {
        val behind = text + listOf(Fact(""), fact).running(gap)
        val place = laid(behind)
        val stays = place.getLineForOffset(behind.length - fact.words.length) == place.getLineForOffset(behind.length - 1)
        val fits = laid(AnnotatedString(fact.words)).lineCount == 1
        text = if (stays || !fits) behind else text + AnnotatedString("\n") + listOf(fact).running(gap)
    }
    return text
}

/**
 * How many of [most] lines each row takes, that needs so many of them by itself; 0 for one that goes. A long one is cut for the short ones
 * behind it, and whole ones go from the end.
 */
internal fun lowered(needs: List<Int>, most: Int): List<Int> {
    var left = most
    return needs.mapIndexed { at, need ->
        val behind = if (need > 1) needs.drop(at + 1).count { it == 1 } else 0
        val takes = minOf(need, left - behind).coerceAtLeast(if (at == 0) 1 else 0)
        takes.also { left -= it }
    }
}

/**
 * How wide each fact stands in one line that has [room]. [wide]: how wide it is by itself. Those of which nothing is answered are left out;
 * the first never is.
 */
internal fun fit(wide: List<Int>, givesWay: List<Boolean>, room: Int, between: Int, least: Int): List<Int> {
    val few = wide.zip(givesWay) { width, gives -> if (gives) minOf(width, least) else width }
    val count = (wide.size downTo 1).find { count -> few.take(count).sum() + between * (count - 1) <= room } ?: return listOf(minOf(wide[0], room))
    val widths = few.take(count).toMutableList()
    // What is left goes to those that are cut, first to the one that lacks least.
    var left = room - widths.sum() - between * (count - 1)
    val cut = widths.indices.filter { widths[it] < wide[it] }.sortedBy { wide[it] }
    cut.forEachIndexed { place, at ->
        val more = (left / (cut.size - place)).coerceAtMost(wide[at] - widths[at])
        widths[at] += more
        left -= more
    }
    return widths
}

private fun MeasureScope.beside(texts: List<Measurable>, widths: List<Int>, room: Constraints, between: Int): MeasureResult {
    val placed = widths.mapIndexed { at, width -> texts[at].measure(Constraints(maxWidth = width)) }
    val width = placed.sumOf { it.width } + between * (placed.size - 1)
    val height = placed.maxOf { it.height }
    return layout(room.constrainWidth(width), room.constrainHeight(height)) {
        var left = 0
        for (one in placed) {
            one.placeRelative(left, (height - one.height) / 2)
            left += one.width + between
        }
    }
}
