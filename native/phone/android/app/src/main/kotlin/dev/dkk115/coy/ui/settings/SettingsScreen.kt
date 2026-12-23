package dev.dkk115.coy.ui.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.SliderState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.ui.parts.Choices
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Hairline
import dev.dkk115.coy.ui.parts.InnerShape
import dev.dkk115.coy.ui.parts.TopBar
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Look
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text
import kotlin.math.roundToInt

/** How the app looks. The computers, the notifications and the lock have their places here once they are built. */
@Composable
fun SettingsScreen(look: Look, says: String, onLook: (Look) -> Unit, onBack: () -> Unit, modifier: Modifier = Modifier, version: Modifier = Modifier) {
    val colors = Coy.colors
    Column(modifier.fillMaxSize().background(colors.sheet).windowInsetsPadding(WindowInsets.safeDrawing)) {
        TopBar(text(R.string.settings), text(R.string.back), onBack)
        Hairline()
        Column(
            Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(Edge),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Column(Modifier.widthIn(max = 560.dp).fillMaxWidth(), Arrangement.spacedBy(28.dp)) {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(text(R.string.appearance), color = colors.muted, style = Type.label)
                    Themes(look, onLook)
                }
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    val name = text(R.string.text_size)
                    Text(name, color = colors.muted, style = Type.label)
                    val state = remember { SliderState(look.textScale, steps = 8, trackRange = Look.SCALES) }
                    state.value = look.textScale
                    Slider(
                        state,
                        onValueChange = { onLook(look.copy(textScale = (it * 20).roundToInt() / 20f)) },
                        modifier = Modifier.semantics { contentDescription = name },
                        thumb = { Box(Modifier.size(24.dp).background(colors.accent, CircleShape)) },
                        track = {
                            SliderDefaults.Track(
                                sliderState = it,
                                modifier = Modifier.height(6.dp),
                                colors =
                                    SliderDefaults.colors(
                                        inactiveTrackColor = colors.plate,
                                        activeTickColor = Color.Transparent,
                                        inactiveTickColor = Color.Transparent,
                                    ),
                                drawStopIndicator = null,
                                thumbTrackGapSize = 0.dp,
                                trackInsideCornerSize = 0.dp,
                            )
                        },
                    )
                    Text(text(R.string.text_size_sample), style = Type.reading)
                }
                Text("Coy $says", version, color = colors.muted, style = Type.meta)
            }
        }
    }
}

@Composable
private fun Themes(look: Look, onLook: (Look) -> Unit) {
    val colors = Coy.colors
    val names = listOf(Look.Theme.System to R.string.system, Look.Theme.Light to R.string.light, Look.Theme.Dark to R.string.dark)
    Box(Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(colors.plate).padding(4.dp)) {
        Choices(gap = 4.dp, ranked = false) {
            names.forEach { (theme, name) ->
                val chosen = look.theme == theme
                Box(
                    Modifier
                        .clip(InnerShape)
                        .background(
                            if (!chosen) {
                                Color.Transparent
                            } else if (colors.dark) {
                                colors.layer3
                            } else {
                                colors.base
                            },
                        ).selectable(chosen, role = Role.RadioButton) { onLook(look.copy(theme = theme)) }
                        .heightIn(min = TouchSize - 4.dp)
                        .padding(horizontal = 8.dp, vertical = 8.dp),
                    Alignment.Center,
                ) { Text(text(name), color = if (chosen) colors.text else colors.muted, style = Type.button, textAlign = TextAlign.Center) }
            }
        }
    }
}
