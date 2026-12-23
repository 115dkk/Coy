package dev.dkk115.coy.ui.theme

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.colorspace.ColorSpaces
import androidx.compose.ui.graphics.compositeOver
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow

/** The colours here are the desktop's: read from its style sheet and compared, and measured on what they stand on. */
class TokensTest {
    private val sheet = File("../../../desktop/assets/theme/css/01-tokens.css").readText().replace(Regex("/\\*.*?\\*/", RegexOption.DOT_MATCHES_ALL), "")

    /** Every declaration of a block that begins with [selector], a later one over an earlier. */
    private fun declared(selector: String): Map<String, String> {
        val found = LinkedHashMap<String, String>()
        for (block in Regex(Regex.escape(selector) + "\\s*\\{([^}]*)\\}").findAll(sheet)) {
            Regex("(--[\\w-]+):\\s*([^;]+);").findAll(block.groupValues[1]).forEach { found[it.groupValues[1]] = it.groupValues[2].trim() }
        }
        return found
    }

    private val base = declared(":root")
    private val light = base + declared(":root[data-mixdog-theme=\"light\"]")

    private fun Map<String, String>.color(name: String): Color = read(getValue(name))

    private fun Map<String, String>.read(value: String): Color {
        Regex("^var\\((--[\\w-]+)\\)$").find(value)?.let { return color(it.groupValues[1]) }
        Regex("^#([0-9a-f]{3}|[0-9a-f]{6})$").find(value)?.let {
            val hex = it.groupValues[1].let { short -> if (short.length == 3) short.map { c -> "$c$c" }.joinToString("") else short }
            return Color(0xFF000000 or hex.toLong(16))
        }
        Regex("^rgba\\((\\d+), (\\d+), (\\d+), ([\\d.]+)\\)$").find(value)?.let {
            val (r, g, b, a) = it.destructured
            return Color(r.toInt(), g.toInt(), b.toInt()).copy(alpha = a.toFloat())
        }
        Regex("^color-mix\\(in srgb, (.+?) ([\\d.]+)%, (.+)\\)$").find(value)?.let {
            val (first, part, second) = it.destructured
            val share = part.toFloat() / 100
            val a = read(first)
            val b = read(second)
            fun mix(x: Float, y: Float) = x * share + y * (1 - share)
            return Color(mix(a.red, b.red), mix(a.green, b.green), mix(a.blue, b.blue), colorSpace = ColorSpaces.Srgb)
        }
        error("no colour: $value")
    }

    private fun same(name: String, meant: Color, here: Color) {
        val far = listOf(meant.red - here.red, meant.green - here.green, meant.blue - here.blue, meant.alpha - here.alpha).maxOf { kotlin.math.abs(it) }
        assertTrue("$name is $here and on the desktop $meant", far <= 1.01f / 255)
    }

    @Test
    fun `every colour is the one of its role on the desktop`() {
        for ((names, tokens) in listOf(base to Tokens.Dark, light to Tokens.Light)) {
            with(tokens) {
                val roles =
                    mapOf(
                        "--mx-window-band" to band,
                        "--mx-workspace-sheet" to sheet,
                        "--mx-bg-base" to base,
                        "--mx-bg-layer-1" to layer1,
                        "--mx-bg-layer-2" to layer2,
                        "--mx-bg-layer-3" to layer3,
                        "--mx-text" to text,
                        "--mx-text-muted" to muted,
                        "--mx-text-accent" to accent,
                        "--mx-accent-bg" to fill,
                        "--mx-grey-50" to onFill,
                        "--mx-border" to border,
                        "--mx-border-muted" to borderMuted,
                        "--mx-border-strong" to borderStrong,
                        "--mx-scrim" to scrim,
                        "--mx-danger" to danger,
                        "--mx-danger-bg" to dangerPlate,
                        "--mx-warning" to warning,
                        "--mx-warning-bg" to warningPlate,
                        "--mx-success" to success,
                        "--mx-success-bg" to successPlate,
                        "--mx-user-bubble" to bubble,
                        "--mx-composer-surface" to composer,
                    )
                roles.forEach { (name, here) -> same(name, names.color(name), here) }
                val tone = if (dark) "--mx-tone-dark-syntax-" else "--mx-tone-light-syntax-"
                mapOf(
                    "comment" to syntax.comment,
                    "keyword" to syntax.keyword,
                    "string" to syntax.string,
                    "number" to syntax.number,
                    "type" to syntax.type,
                    "function" to syntax.function,
                    "meta" to syntax.meta,
                ).forEach { (name, here) -> same(tone + name, names.color(tone + name), here) }
            }
        }
    }

    private fun light(color: Color): Double {
        fun part(x: Float) = if (x <= 0.04045f) x / 12.92 else ((x + 0.055) / 1.055).pow(2.4)
        return 0.2126 * part(color.red) + 0.7152 * part(color.green) + 0.0722 * part(color.blue)
    }

    private fun contrast(a: Color, b: Color) = light(a).let { x -> light(b).let { y -> (max(x, y) + 0.05) / (min(x, y) + 0.05) } }

    @Test
    fun `all that is read stands out from what it stands on`() {
        for (tokens in listOf(Tokens.Dark, Tokens.Light)) {
            with(tokens) {
                val pairs =
                    listOf(sheet, base, bubble).flatMap { ground ->
                        listOf(text, muted, accent, warning, danger, success).map { Triple(it, ground, "$it on $ground") }
                    } +
                        listOf(
                            Triple(onFill, fill, "the filled button"),
                            Triple(text, plate.compositeOver(base), "the quiet button on a card"),
                            Triple(accent, accentPlate.compositeOver(base), "the button offered first"),
                            Triple(text, layer1, "code"),
                            Triple(muted, layer1, "the language of a block of code"),
                            Triple(warning, warningPlate, "a warning on its plate"),
                        ) +
                        with(syntax) { listOf(comment, keyword, string, number, type, function, meta) }.map { Triple(it, layer1, "$it in code") }
                for ((ink, ground, what) in pairs) {
                    val found = contrast(ink, ground)
                    assertTrue("$what, ${if (dark) "dark" else "light"}: $found", found >= 4.5)
                }
            }
        }
        assertEquals(21.0, contrast(Color.White, Color.Black), 0.01)
    }
}
