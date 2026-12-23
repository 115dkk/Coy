package dev.dkk115.coy.ui.theme

import android.provider.Settings
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.text.selection.LocalTextSelectionColors
import androidx.compose.foundation.text.selection.TextSelectionColors
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.Hyphens
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import dev.dkk115.coy.R

private val Pretendard =
    FontFamily(
        Font(R.font.pretendard_medium, FontWeight.Medium),
        Font(R.font.pretendard_semibold, FontWeight.SemiBold),
        Font(R.font.pretendard_bold, FontWeight.Bold),
    )

private val CoyMono = FontFamily(Font(R.font.coymono_regular, FontWeight.Medium))

/**
 * The sizes of the text. What is read in long pieces is a step larger than on the desktop, since a phone is held at arm's length and moves.
 * Nothing that has to be read is smaller than [meta].
 */
@Immutable
object Type {
    private val base =
        TextStyle(
            fontFamily = Pretendard,
            fontWeight = FontWeight.Medium,
            lineHeightStyle = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None),
            // Korean and Japanese break between words and phrases: a word that is cut in two at each line is hard to read.
            lineBreak = LineBreak(LineBreak.Strategy.HighQuality, LineBreak.Strictness.Strict, LineBreak.WordBreak.Phrase),
        )

    /** The name of a screen. */
    val page =
        base.copy(fontSize = 22.sp, lineHeight = 30.sp, fontWeight = FontWeight.Bold, letterSpacing = (-0.01).em, hyphens = Hyphens.Auto)
    val title =
        base.copy(
            fontSize = 17.sp,
            lineHeight = 24.sp,
            fontWeight = FontWeight.SemiBold,
            letterSpacing = (-0.01).em,
            // Large text leaves too little room for some German words: they break where they may.
            hyphens = Hyphens.Auto,
        )

    /** An answer, and what the person wrote. */
    val reading = base.copy(fontSize = 16.sp, lineHeight = 26.sp)
    val body = base.copy(fontSize = 15.sp, lineHeight = 22.sp)

    /** The line that names an entry of a list. */
    val entry = base.copy(fontSize = 16.sp, lineHeight = 23.sp, fontWeight = FontWeight.SemiBold, letterSpacing = (-0.005).em)
    val button = base.copy(fontSize = 15.sp, lineHeight = 20.sp, fontWeight = FontWeight.SemiBold)
    val label = base.copy(fontSize = 13.sp, lineHeight = 18.sp, fontWeight = FontWeight.SemiBold)

    /** Numbers in it keep their width, since many of them count while they are looked at. */
    val meta = base.copy(fontSize = 13.sp, lineHeight = 18.sp, fontFeatureSettings = "tnum")
    val code = base.copy(fontFamily = CoyMono, fontSize = 13.sp, lineHeight = 20.sp, lineBreak = LineBreak.Simple)

    val mono: FontFamily get() = CoyMono
}

/** Whether things move. False when the person has turned animations off for the phone. */
val LocalMotion = staticCompositionLocalOf { true }

private val LocalTokens = staticCompositionLocalOf { Tokens.Light }

object Coy {
    val colors: Tokens
        @Composable @ReadOnlyComposable
        get() = LocalTokens.current
}

/** How the app looks, as the person has set it. */
@Immutable
data class Look(val theme: Theme = Theme.System, val textScale: Float = 1f) {
    enum class Theme { System, Light, Dark }

    companion object {
        val SCALES = 0.85f..1.3f
    }
}

@Composable
fun Look.isDark(): Boolean = when (theme) {
    Look.Theme.System -> isSystemInDarkTheme()
    Look.Theme.Light -> false
    Look.Theme.Dark -> true
}

@Composable
fun CoyTheme(look: Look = Look(), content: @Composable () -> Unit) {
    val tokens = if (look.isDark()) Tokens.Dark else Tokens.Light
    val resolver = LocalContext.current.contentResolver
    val moves = remember(resolver) { Settings.Global.getFloat(resolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) > 0f }
    // Material's own parts (sheets, the slider, ripples) take their colours from here.
    val scheme =
        with(tokens) {
            (if (dark) darkColorScheme() else lightColorScheme()).copy(
                primary = accent,
                onPrimary = sheet,
                primaryContainer = fill,
                onPrimaryContainer = onFill,
                secondary = accent,
                onSecondary = sheet,
                secondaryContainer = layer2,
                onSecondaryContainer = text,
                background = sheet,
                onBackground = text,
                surface = sheet,
                onSurface = text,
                surfaceVariant = layer1,
                onSurfaceVariant = muted,
                surfaceContainerLowest = sheet,
                surfaceContainerLow = if (dark) band else base,
                surfaceContainer = base,
                surfaceContainerHigh = layer1,
                surfaceContainerHighest = layer2,
                outline = borderStrong,
                outlineVariant = borderMuted,
                error = danger,
                onError = sheet,
                errorContainer = dangerPlate,
                onErrorContainer = danger,
                scrim = scrim,
            )
        }
    val density = LocalDensity.current
    MaterialTheme(colorScheme = scheme) {
        CompositionLocalProvider(
            LocalTokens provides tokens,
            LocalContentColor provides tokens.text,
            LocalTextStyle provides Type.body,
            LocalMotion provides (LocalMotion.current && moves),
            LocalTextSelectionColors provides TextSelectionColors(tokens.accent, tokens.accent.copy(alpha = 0.32f)),
            // On top of what the phone is set to, and by the same rule for large sizes.
            LocalDensity provides if (look.textScale == 1f) density else Density(density.density, density.fontScale * look.textScale),
            content = content,
        )
    }
}
