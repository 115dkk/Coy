package dev.dkk115.coy.words

import android.content.res.Resources
import androidx.annotation.PluralsRes
import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.ui.platform.LocalResources
import dev.dkk115.coy.R
import dev.dkk115.coy.model.ModelGroup
import dev.dkk115.coy.model.Say

/** The language of the strings that the system chose for this app. */
internal val Resources.language: String get() = getString(R.string.language)

/** A string with its names filled in, and in Korean with the particles that fit them. */
fun Resources.text(
    @StringRes id: Int,
    vararg names: Any,
): String = if (names.isEmpty()) getString(id) else fitted(getString(id, *names))

/** A string that counts something; its other names come after the count. */
fun Resources.counted(
    @PluralsRes id: Int,
    count: Int,
    vararg names: Any,
): String = fitted(getQuantityString(id, count, count, *names))

/** Facts or names where there is one text for them and nothing else: a notification, what a screen reader says, a sentence. */
fun Resources.listed(facts: List<String>): String = facts.joinToString(if (language == "ja" || language.startsWith("zh")) "\u3001" else ", ")

private fun Resources.fitted(text: String) = if (language == "ko") fitParticles(text) else text

@Composable
@ReadOnlyComposable
fun text(
    @StringRes id: Int,
    vararg names: Any,
): String = LocalResources.current.text(id, *names)

@Composable
@ReadOnlyComposable
fun counted(
    @PluralsRes id: Int,
    count: Int,
    vararg names: Any,
): String = LocalResources.current.counted(id, count, *names)

/** What stands in `{{…}}` in a key of the desktop's catalogs. */
private val PLACE = Regex("\\{\\{\\s*(\\w+)\\s*\\}\\}")

/**
 * The words of a page of the computer's settings. A string has its names in the order in which its English key does (`placeholders` in
 * strings.mjs). A key that this app does not know comes from a newer computer: it is English that can be read.
 */
fun Resources.text(say: Say, strings: Map<String, Int> = SETTINGS): String {
    if (say.own) return say.text
    COUNTED_SETTINGS[say.text]?.let { return counted(it, say.given["count"]?.toIntOrNull() ?: 0) }
    val id = strings[say.text] ?: return PLACE.replace(say.text) { say.given[it.groupValues[1]] ?: it.value }
    // The one name that stands for a number in the resources is the count.
    val names = PLACE.findAll(say.text).mapTo(LinkedHashSet()) { it.groupValues[1] }
    val given = names.map<String, Any> { if (it == "count") say.given[it]?.toIntOrNull() ?: 0 else say.given[it].orEmpty() }.toTypedArray()
    return text(id, *given)
}

@Composable
@ReadOnlyComposable
fun text(say: Say): String = LocalResources.current.text(say)

private val DUAL =
    mapOf(
        "이(가)" to ("이" to "가"),
        "을(를)" to ("을" to "를"),
        "은(는)" to ("은" to "는"),
        "과(와)" to ("과" to "와"),
        "와(과)" to ("과" to "와"),
        "(으)로" to ("으로" to "로"),
    )

private val PARTICLE = Regex("([^\\s\"'”’」』)\\]])([\"'”’」』)\\]]*)(이\\(가\\)|을\\(를\\)|은\\(는\\)|과\\(와\\)|와\\(과\\)|\\(으\\)로)")

/**
 * Chooses the Korean particle that fits the word before it, where the text has both: `○○을(를)`. The rule is the one of the desktop's
 * catalogs (native/desktop/assets/i18n/reference/ko-particle.ts).
 */
internal fun fitParticles(text: String): String = PARTICLE.replace(text) { found ->
    val (last, closing, dual) = found.destructured
    val (closed, open) = DUAL.getValue(dual)
    val ng = last == "g" && text.getOrNull(found.range.first - 1) == 'n'
    val ending = if (ng) IEUNG else finalConsonant(last.single())
    // ㄹ is followed by 로 as a vowel is.
    last + closing + if (ending == 0 || (ending == RIEUL && dual == "(으)로")) open else closed
}

private const val RIEUL = 8
private const val IEUNG = 21

/** The place of the syllable's last consonant, or of that of a digit or a Latin letter as it is read at the end; 0 for none. */
private fun finalConsonant(c: Char): Int = when (c) {
    in '가'..'힣' -> (c - '가') % 28
    in '0'..'9' -> intArrayOf(21, 8, 0, 16, 0, 0, 1, 8, 8, 0)[c - '0']
    'l', 'L', 'R' -> RIEUL
    'm', 'M' -> 16
    'n', 'N' -> 4
    else -> 0
}

/** The models that run on the computer itself, by the core's id. */
private const val LOCAL = "mixdog-local"

/** The provider as a person reads it. The names of the others are the same in every language. */
@Composable
fun ModelGroup.title(): String = if (provider == LOCAL) text(R.string.local_models) else name
