package dev.dkk115.coy.ui.conversation

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.core.RefusedException
import dev.dkk115.coy.model.SkillName
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Hairline
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Pressable
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.SETTINGS
import dev.dkk115.coy.words.text
import kotlinx.coroutines.delay

/** What a message can name where it goes: the skills there, and the [files] of the project for what is typed; null where there is none. */
@Stable
class Names(val skills: suspend () -> List<SkillName> = { emptyList() }, val files: (suspend (String) -> List<String>)? = null) {
    /** The skills as they were read last. */
    internal var known by mutableStateOf<Told<SkillName>?>(null)

    internal val words: Set<String> get() = known?.all.orEmpty().mapTo(HashSet()) { it.name }

    internal suspend fun read() {
        known = told(skills)
    }
}

/** The [commands] that can be given where a message is written, and what gives one. */
@Immutable
internal class Commands(val all: List<Command> = emptyList(), val give: (Command) -> Unit = {})

/** "@" or "$" with what is typed after it, up to the cursor. */
internal data class Sign(val skill: Boolean, val from: Int, val to: Int, val words: String)

internal const val FILE_SIGN = '@'
internal const val SKILL_SIGN = '$'

/** What may stand before a sign. After anything else it is part of a word, as in an address. */
internal fun opens(before: Char?) = before == null || before.isWhitespace() || before in "([{\"'"

/** The sign whose name is typed at the cursor. The rules are those of the desktop's field (mentions.rs). */
internal fun signAt(text: CharSequence, cursor: TextRange): Sign? {
    if (!cursor.collapsed) return null
    // A name stands on one line.
    val begins = text.lastIndexOf('\n', cursor.start - 1) + 1
    val line = text.substring(begins, cursor.start)
    return (fileIn(line) ?: skillIn(line)?.takeUnless { inCode(text, begins, line.substring(0, it.from)) })
        ?.let { it.copy(from = it.from + begins, to = cursor.start) }
}

private fun fileIn(line: String): Sign? {
    var at = line.lastIndexOf(FILE_SIGN)
    while (at >= 0) {
        val rest = line.substring(at + 1)
        // A name with a space is typed in quotes, as it is written.
        val words = if (rest.startsWith('"')) unclosed(rest) else rest.takeIf { name -> name.none { it.isWhitespace() || it == '"' } }
        if (words != null && opens(line.getOrNull(at - 1))) return Sign(false, at, line.length, words)
        at = if (at == 0) -1 else line.lastIndexOf(FILE_SIGN, at - 1)
    }
    return null
}

/** The name in quotes whose last one is still to come. */
private fun unclosed(quoted: String): String? {
    val name = StringBuilder()
    var at = 1
    while (at < quoted.length) {
        val next = quoted.getOrNull(at + 1)
        when {
            quoted[at] == '"' -> return null
            quoted[at] == '\\' && (next == '"' || next == '\\') -> name.append(quoted[++at])
            else -> name.append(quoted[at])
        }
        at++
    }
    return name.toString()
}

private val OWN_NAME = Regex("(?!-)[a-z0-9-]{0,64}")
private val PLUGIN_NAME = Regex("[A-Za-z0-9_.-]*:[A-Za-z0-9_.:-]*")
private val AMOUNT = Regex("[0-9]+")

private fun skillIn(line: String): Sign? {
    val at = line.lastIndexOf(SKILL_SIGN)
    if (at < 0 || !opens(line.getOrNull(at - 1))) return null
    val words = line.substring(at + 1)
    val name = (OWN_NAME.matches(words) || PLUGIN_NAME.matches(words)) && !AMOUNT.matches(words)
    return if (name) Sign(true, at, line.length, words) else null
}

/** In code a "$" is a variable of a shell. [ahead]: what stands before it on its line, which begins at [begins]. */
private fun inCode(text: CharSequence, begins: Int, ahead: String): Boolean =
    ahead.count { it == '`' } % 2 == 1 || text.substring(0, begins).lineSequence().count { it.trimStart().startsWith("```") } % 2 == 1

/** The same for the sign at [at]. */
internal fun inCode(text: CharSequence, at: Int): Boolean {
    val begins = text.lastIndexOf('\n', at) + 1
    return inCode(text, begins, text.substring(begins, at))
}

/** A path as it is written into the text. One that would not be read back whole is in quotes. */
internal fun pathWritten(path: String): String = if (path.any { it.isWhitespace() || it == '"' } || path.last() in ".,;:!?)]}'") {
    "$FILE_SIGN\"${path.replace("\\", "\\\\").replace("\"", "\\\"")}\""
} else {
    "$FILE_SIGN$path"
}

/** Writes [name] where the sign and what was typed after it stand, and goes on after a space. */
internal fun TextFieldState.write(name: String) {
    val sign = signAt(text, selection) ?: return
    edit {
        val spaced = asCharSequence().getOrNull(sign.to) == ' '
        replace(sign.from, sign.to, if (spaced) name else "$name ")
        placeCursorBeforeCharAt(sign.from + name.length + 1)
    }
}

/** Begins a name at the cursor, for whoever does not know the [sign] or has it on another page of the keyboard. */
internal fun TextFieldState.begin(sign: Char) = edit {
    val at = selection.min
    val written = if (opens(asCharSequence().getOrNull(at - 1))) "$sign" else " $sign"
    replace(at, selection.max, written)
    placeCursorBeforeCharAt(at + written.length)
}

/** [command]: it is given at a touch, and nothing is written. */
private class Offer(val key: String, val icon: ImageVector?, val name: String, val under: String, val written: String, val command: Command? = null)

/** What came of a question; without [all] it failed. */
internal class Told<T>(val all: List<T>?)

private suspend fun <T> told(ask: suspend () -> List<T>): Told<T> = try {
    Told(ask())
} catch (_: RefusedException) {
    Told(null)
}

/** For so long nothing may be typed before the computer is asked again. */
private const val PAUSE_MS = 120L

/** An answer that comes sooner needs no word that it is on its way. */
private const val SOON_MS = 300L

/**
 * The [commands] that the slash in [field] can become, and those of plugins, over the text, while the field has the [keys]. There is no list
 * when there is none that fits.
 */
@Composable
internal fun CommandList(field: TextFieldState, names: Names, commands: Commands, keys: Keys, short: Boolean, modifier: Modifier = Modifier) {
    val typed by remember(field) { derivedStateOf { slashIn(field.text) } }
    val word = typed?.takeIf { keys.here } ?: return
    LaunchedEffect(names) { names.read() }
    val resources = LocalResources.current
    val offers =
        remember(word, names.known, commands, resources) {
            val own = commands.all.that(word).map { Offer("command/$it", null, it.shown, resources.getString(it.about), "", it) }
            val ofPlugins = names.known?.all.orEmpty().filter { ':' in it.name && it.name.contains(word, ignoreCase = true) }
            own + ofPlugins.map { Offer("plugin/${it.name}", null, "/${it.name}", it.about, "/${it.name} ") }
        }
    if (offers.isEmpty()) return
    val label = text(R.string.commands)
    val list = rememberLazyListState()
    LaunchedEffect(list, word) { list.scrollToItem(0) }
    Column(modifier.fillMaxWidth()) {
        LazyColumn(Modifier.heightIn(max = if (short) 72.dp else 236.dp).semantics { contentDescription = label }, list) {
            items(offers, key = { it.key }) { offer ->
                OfferRow(offer) { if (offer.command != null) commands.give(offer.command) else field.setTextAndPlaceCursorAtEnd(offer.written) }
            }
        }
        Hairline()
    }
}

/**
 * The names that the sign at the cursor of [field] can become, over the text, while the field has the [keys]. [short]: there is room for one
 * of them and the beginning of the next.
 */
@Composable
internal fun NameList(field: TextFieldState, names: Names, keys: Keys, short: Boolean, modifier: Modifier = Modifier) {
    val typed by remember(field) { derivedStateOf { signAt(field.text, field.selection) } }
    val sign = typed?.takeIf { keys.here && (it.skill || names.files != null) }
    val words = sign?.words.orEmpty()
    var files by remember(names) { mutableStateOf<Told<String>?>(null) }
    var late by remember { mutableStateOf(false) }
    // They are read anew whenever somebody begins a name: the settings may have changed them. Those from before stand there until then.
    LaunchedEffect(names, sign?.skill) { if (sign?.skill == true) names.read() }
    val skills = names.known
    LaunchedEffect(names, sign?.skill, words) {
        if (sign?.skill != false) {
            files = null
        } else {
            if (files != null) delay(PAUSE_MS)
            files = told { names.files?.invoke(words).orEmpty() }
        }
    }
    LaunchedEffect(sign?.skill) {
        late = false
        delay(SOON_MS)
        late = true
    }
    if (sign == null) return
    val resources = LocalResources.current
    val all = if (sign.skill) skills else files
    val offers =
        remember(sign.skill, skills, files, words, resources) {
            if (sign.skill) {
                skills?.all.orEmpty().offered(words) { about -> SETTINGS[about]?.let(resources::getString) ?: about }
            } else {
                files?.all.orEmpty().map(::fileOffer)
            }
        }
    val label = text(if (sign.skill) R.string.start_skills else R.string.project_files)
    Column(modifier.fillMaxWidth()) {
        when {
            offers.isNotEmpty() -> {
                val list = rememberLazyListState()
                // The best one is seen first, whatever was looked at before.
                LaunchedEffect(list, sign.skill, words) { list.scrollToItem(0) }
                LazyColumn(Modifier.heightIn(max = if (short) 72.dp else 236.dp).semantics { contentDescription = label }, list) {
                    items(offers, key = { it.key }) { OfferRow(it) { field.write(it.written) } }
                }
            }

            all == null -> {
                if (late) Note(text(if (sign.skill) R.string.skills_loading else R.string.files_searching), working = true)
            }

            all.all == null -> {
                Note(text(if (sign.skill) R.string.skills_unavailable else R.string.search_failed))
            }

            !sign.skill -> {
                Note(text(R.string.no_such_file))
            }

            else -> {
                Note(text(if (all.all.isEmpty()) R.string.no_skills else R.string.no_such_skill))
            }
        }
        if (offers.isNotEmpty() || all != null || late) Hairline()
    }
}

/** Those whose name begins with [words], then those that have it further on. */
private fun List<SkillName>.offered(words: String, say: (String) -> String): List<Offer> = filter { it.name.contains(words, ignoreCase = true) }
    .sortedBy { !it.name.startsWith(words, ignoreCase = true) }
    .map { Offer("skill/${it.name}", Icons.Skill, it.name, say(it.about), "$SKILL_SIGN${it.name}") }

private fun fileOffer(path: String): Offer {
    val folder = path.endsWith('/')
    val whole = path.trimEnd('/')
    return Offer(
        "file/$path",
        if (folder) Icons.Folder else Icons.File,
        whole.substringAfterLast('/'),
        whole.substringBeforeLast('/', ""),
        pathWritten(path),
    )
}

@Composable
private fun OfferRow(offer: Offer, onPick: () -> Unit) {
    Pressable(onPick, Modifier.fillMaxWidth()) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(horizontal = 16.dp, vertical = 6.dp),
            Arrangement.spacedBy(12.dp),
            Alignment.CenterVertically,
        ) {
            offer.icon?.let { Glyph(it, size = 20.dp, tint = Coy.colors.muted) }
            Column(Modifier.weight(1f)) {
                // A command has the colour that it has in the field.
                val ink = if (offer.icon == null) Coy.colors.accent else Color.Unspecified
                Text(offer.name, color = ink, style = Type.label, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
                if (offer.under.isNotEmpty()) {
                    Text(offer.under, color = Coy.colors.muted, style = Type.meta, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
        }
    }
}

@Composable
private fun Note(words: String, working: Boolean = false) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(horizontal = 16.dp, vertical = 6.dp).semantics { liveRegion = LiveRegionMode.Polite },
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        if (working) WorkingMark(size = 16.dp, color = Coy.colors.muted)
        Text(words, color = Coy.colors.muted, style = Type.label)
    }
}
