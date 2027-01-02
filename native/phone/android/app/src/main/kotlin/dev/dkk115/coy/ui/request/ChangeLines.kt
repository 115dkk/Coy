package dev.dkk115.coy.ui.request

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Change
import dev.dkk115.coy.model.ChangedLine
import dev.dkk115.coy.model.LineKind
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.withoutDisguise
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text

/**
 * What an edit would do, line by line. Long lines go on below: nobody has to push them sideways to see what they allow. A sign tells what goes
 * from what comes, besides the colour.
 */
internal fun LazyListScope.change(change: Change, column: Modifier) {
    change.parts.forEachIndexed { place, part ->
        // Of the file that the request names, the name stands above already.
        if (part.path != change.path && part.path != change.parts.getOrNull(place - 1)?.path) {
            item { Text(part.path, column.padding(top = if (place > 0) 10.dp else 0.dp, bottom = 6.dp), style = Type.code) }
        }
        val digits = if (part.numbered) part.lines.maxOf { it.number ?: 0 }.toString().length else 0
        itemsIndexed(part.lines, contentType = { _, _ -> "line" }) { at, line ->
            val top = if (at == 0) ROUND else 0.dp
            val bottom = if (at == part.lines.lastIndex) ROUND else 0.dp
            Line(line, digits, column.clip(RoundedCornerShape(top, top, bottom, bottom)))
        }
        item { Spacer(Modifier.height(10.dp)) }
    }
    if (change.cut) item { Text(text(R.string.change_cut), column.padding(bottom = 6.dp), color = Coy.colors.muted, style = Type.body.breaking) }
    item { Spacer(Modifier.height(10.dp)) }
}

private val ROUND = 10.dp

/** How wide a digit of the code font is, of its size, and a little more. */
private const val DIGIT = 0.62f

/** Room for a number: one that is cut names another line. The size is taken first, for the phone enlarges small letters more than large ones. */
@Composable
@ReadOnlyComposable
internal fun digitsWide(digits: Int) = with(LocalDensity.current) { Type.code.fontSize.toDp() } * DIGIT * digits.toFloat()

@Composable
private fun Line(line: ChangedLine, digits: Int, modifier: Modifier) {
    val colors = Coy.colors
    val (sign, ink, plate) =
        when (line.kind) {
            LineKind.Added -> Triple("+", colors.success, colors.successPlate)
            LineKind.Removed -> Triple("\u2212", colors.danger, colors.dangerPlate)
            LineKind.Same -> Triple(" ", colors.muted, colors.layer1)
        }
    val shown = remember(line) { withoutDisguise(line.text) }
    Row(modifier.background(plate).padding(horizontal = 10.dp, vertical = 1.dp).semantics(mergeDescendants = true) {}, Arrangement.spacedBy(8.dp)) {
        if (digits > 0) {
            Text(
                line.number?.toString().orEmpty(),
                Modifier.width(digitsWide(digits)),
                colors.muted,
                style = Type.code,
                textAlign = TextAlign.End,
                maxLines = 1,
            )
        }
        Text(sign, color = ink, style = Type.code)
        Text(shown, Modifier.weight(1f), color = if (line.kind == LineKind.Same) colors.muted else colors.text, style = Type.code)
    }
}
