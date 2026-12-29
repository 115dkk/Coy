package dev.dkk115.coy.ui.side

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.ui.parts.BesideLine
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text

// `/btw` in the field for a message asks the side chat. The desktop reads it by the same rule (`commands.rs`, `composer.rs`).

private val NAMES = listOf("/btw", "/side")

/**
 * What was written behind `/btw`, when [text] is that: a question for the side chat, or nothing. It never goes to the agent, whatever else
 * is with it in the field.
 */
internal fun besideIn(text: CharSequence): String? {
    val words = text.trim()
    val name = words.takeWhile { !it.isWhitespace() }
    return words.drop(name.length).trim().toString().takeIf { NAMES.any { it.contentEquals(name, ignoreCase = true) } }
}

/** Why a question stays in the field and goes nowhere. */
enum class Unasked(val words: Int) {
    /** There are files with it. */
    Files(R.string.side_no_files),

    /** The computer's Coy has no side chats. */
    OldComputer(R.string.side_chat_old),

    /** There is no conversation yet that it could be about. */
    NoTask(R.string.side_first),
}

/** Says it over the field. */
@Composable
internal fun UnaskedLine(why: Unasked, modifier: Modifier = Modifier) = UnaskedLine(text(why.words), modifier)

@Composable
internal fun UnaskedLine(why: String, modifier: Modifier = Modifier) {
    Row(
        modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = 4.dp).semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
        Arrangement.spacedBy(8.dp),
    ) {
        BesideLine(Type.body) { Glyph(Icons.Alert, size = 17.dp, tint = Coy.colors.warning) }
        Text(why, style = Type.body.breaking)
    }
}
