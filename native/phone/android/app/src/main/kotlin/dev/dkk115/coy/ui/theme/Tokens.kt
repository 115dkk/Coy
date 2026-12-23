package dev.dkk115.coy.ui.theme

import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.Color

/**
 * The colours of the desktop by their roles there (native/desktop/assets/theme/css/01-tokens.css). A test holds each value against that
 * file, so a colour that changes on the desktop does not stay behind here.
 *
 * From back to front: [sheet] is what is read on, [base] a card on it, [layer1] to [layer3] steps above that.
 */
@Immutable
data class Tokens(
    val dark: Boolean,
    val band: Color,
    val sheet: Color,
    val base: Color,
    val layer1: Color,
    val layer2: Color,
    val layer3: Color,
    val text: Color,
    val muted: Color,
    /** What can be pressed, and what runs. */
    val accent: Color,
    /** The one filled button of a screen. */
    val fill: Color,
    val onFill: Color,
    val border: Color,
    val borderMuted: Color,
    val borderStrong: Color,
    val scrim: Color,
    val danger: Color,
    val dangerPlate: Color,
    /** Something waits for the person. */
    val warning: Color,
    val warningPlate: Color,
    val success: Color,
    val successPlate: Color,
    val bubble: Color,
    val composer: Color,
    val syntax: Syntax,
) {
    @Immutable
    data class Syntax(val comment: Color, val keyword: Color, val string: Color, val number: Color, val type: Color, val function: Color, val meta: Color)

    /** A plate that is only a little of the ink: the quiet button, a chip. */
    val plate: Color get() = text.copy(alpha = if (dark) 0.09f else 0.06f)

    /** The plate of what is chosen, or offered first among equals. */
    val accentPlate: Color get() = accent.copy(alpha = if (dark) 0.16f else 0.1f)

    companion object {
        val Dark =
            Tokens(
                dark = true,
                band = Color(0xFF18181B),
                sheet = Color(0xFF111113),
                base = Color(0xFF222225),
                layer1 = Color(0xFF2A2A2D),
                layer2 = Color(0xFF323236),
                layer3 = Color(0xFF3D3D41),
                text = Color(0xFFE9E9E9),
                muted = Color(0xFFA8A8A8),
                accent = Color(0xFF5BB0FF),
                fill = Color(0xFF1967D2),
                onFill = Color(0xFFFFFFFF),
                border = Color(0xFFFFFFFF).copy(alpha = 0.125f),
                borderMuted = Color(0xFFFFFFFF).copy(alpha = 0.09f),
                borderStrong = Color(0xFFFFFFFF).copy(alpha = 0.24f),
                scrim = Color(0xFF000000).copy(alpha = 0.5f),
                danger = Color(0xFFFF6E69),
                dangerPlate = Color(0xFF4A1618),
                warning = Color(0xFFFFB52E),
                warningPlate = Color(0xFF4A3913),
                success = Color(0xFF3DDC6E),
                successPlate = Color(0xFF123D20),
                bubble = Color(0xFF1C1C1E),
                composer = Color(0xFF232326),
                syntax =
                    Syntax(
                        comment = Color(0xFF78AA68),
                        keyword = Color(0xFF5AA9FF),
                        string = Color(0xFFF0A070),
                        number = Color(0xFF8FD18A),
                        type = Color(0xFF3FD0B4),
                        function = Color(0xFFE8CF70),
                        meta = Color(0xFFF58585),
                    ),
            )

        val Light =
            Tokens(
                dark = false,
                band = Color(0xFFF7F7F7),
                sheet = Color(0xFFFCFCFC),
                base = Color(0xFFFFFFFF),
                layer1 = Color(0xFFF3F3F3),
                layer2 = Color(0xFFEEEEEE),
                layer3 = Color(0xFFE8E8E8),
                text = Color(0xFF222222),
                muted = Color(0xFF606060),
                accent = Color(0xFF0A5FD1),
                fill = Color(0xFF1967D2),
                onFill = Color(0xFFFFFFFF),
                border = Color(0xFF141414).copy(alpha = 0.15f),
                borderMuted = Color(0xFF141414).copy(alpha = 0.1f),
                borderStrong = Color(0xFF141414).copy(alpha = 0.3f),
                scrim = Color(0xFF141414).copy(alpha = 0.5f),
                danger = Color(0xFFC8201F),
                dangerPlate = Color(0xFFFDEAEA),
                warning = Color(0xFFA35200),
                warningPlate = Color(0xFFFFF3D9),
                success = Color(0xFF077528),
                successPlate = Color(0xFFE1F7E7),
                bubble = Color(0xFFF1F1F1),
                composer = Color(0xFFFFFFFF),
                syntax =
                    Syntax(
                        comment = Color(0xFF565C67),
                        keyword = Color(0xFF0A55C4),
                        string = Color(0xFFA03909),
                        number = Color(0xFF05675D),
                        type = Color(0xFF0A647C),
                        function = Color(0xFF7A5700),
                        meta = Color(0xFFAE2626),
                    ),
            )
    }
}
