package dev.dkk115.coy.ui.settings

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Asking
import dev.dkk115.coy.ui.parts.Choices
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Group
import dev.dkk115.coy.ui.parts.Hairline
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.InnerShape
import dev.dkk115.coy.ui.parts.Line
import dev.dkk115.coy.ui.parts.Lines
import dev.dkk115.coy.ui.parts.SwitchLine
import dev.dkk115.coy.ui.parts.TopBar
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Look
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text
import kotlin.math.roundToInt

/** A computer in the settings: its name, and how it stands in words. [last]: when it was last there, of one that is not. */
data class ComputerLine(val id: String, val name: String, val state: String, val last: String? = null)

data class SettingsActions(
    val back: () -> Unit = {},
    val computer: (String) -> Unit = {},
    val connect: () -> Unit = {},
    val look: (Look) -> Unit = {},
    val lock: (Boolean) -> Unit = {},
    val phoneSettings: () -> Unit = {},
    /** Has the phone ask for notifications, or opens the page of its settings where they are turned on and chosen. */
    val notes: () -> Unit = {},
    val stay: (Boolean) -> Unit = {},
    val receiving: () -> Unit = {},
    val about: () -> Unit = {},
    val updates: UpdateActions = UpdateActions(),
)

/**
 * [lockable]: the phone has a lock of its own, which the app's needs. [notes]: the phone lets the app show notifications. [updating]: a newer
 * version stands above everything else.
 */
@Composable
fun SettingsScreen(
    computers: List<ComputerLine>,
    look: Look,
    locked: Boolean,
    lockable: Boolean,
    version: String,
    notes: Boolean,
    stays: Boolean,
    actions: SettingsActions,
    modifier: Modifier = Modifier,
    asking: Asking = Asking.OnMobile,
    updating: Updating? = null,
) {
    val colors = Coy.colors
    SettingsPage(text(R.string.settings), actions.back, modifier) {
        if (updating?.state?.offer != null) UpdateCard(updating, actions.updates)
        Group(text(R.string.computers_name)) {
            val add = @Composable { Line(text(R.string.add_computer), icon = Icons.Plus, tint = colors.accent, leads = false, onClick = actions.connect) }
            val each = computers.map { one -> @Composable { Line(one.name, under = one.state, more = one.last) { actions.computer(one.id) } } }
            Lines(*each.toTypedArray(), add)
        }
        Group(text(R.string.notifications)) {
            Lines(
                {
                    Line(
                        text(if (notes) R.string.notify_choose else R.string.notify_allow),
                        under = text(R.string.notify_off).takeIf { !notes },
                        onClick = actions.notes,
                    )
                },
                { SwitchLine(text(R.string.keep_connected), text(R.string.keep_connected_why), stays, actions.stay) },
            )
        }
        Group(text(R.string.files_title)) { Lines({ Line(text(R.string.receive_files), under = text(asking.title), onClick = actions.receiving) }) }
        Group(text(R.string.appearance)) { Themes(look, actions.look) }
        Group(text(R.string.text_size)) { TextSize(look, actions.look) }
        Lines(
            {
                if (lockable) {
                    SwitchLine(text(R.string.lock), text(R.string.lock_why), locked, actions.lock)
                } else {
                    Line(text(R.string.lock), under = text(R.string.lock_needs), onClick = actions.phoneSettings)
                }
            },
        )
        Lines({ Line(text(R.string.about), under = "Coy $version", onClick = actions.about) })
    }
}

/** A page of the settings: a title, with whose they are [under] it, and what scrolls below in a column that can be read on a tablet. */
@Composable
internal fun SettingsPage(
    title: String,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    under: String? = null,
    scroll: ScrollState = rememberScrollState(),
    content: @Composable ColumnScope.() -> Unit,
) {
    Column(modifier.fillMaxSize().background(Coy.colors.sheet).windowInsetsPadding(WindowInsets.safeDrawing)) {
        TopBar(
            title,
            text(R.string.back),
            onBack,
            under = under?.let { { Text(it, color = Coy.colors.muted, style = Type.meta, maxLines = 1, overflow = TextOverflow.Ellipsis) } },
        )
        Hairline()
        Column(
            Modifier.weight(1f).fillMaxWidth().verticalScroll(scroll).padding(horizontal = 14.dp, vertical = Edge),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) { Column(Modifier.widthIn(max = 560.dp).fillMaxWidth(), Arrangement.spacedBy(28.dp), content = content) }
    }
}

@Composable
private fun TextSize(look: Look, onLook: (Look) -> Unit) {
    val colors = Coy.colors
    val name = text(R.string.text_size)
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
