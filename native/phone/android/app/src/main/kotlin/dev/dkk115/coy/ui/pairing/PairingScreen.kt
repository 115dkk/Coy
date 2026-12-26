package dev.dkk115.coy.ui.pairing

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.keepScreenOn
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import dev.dkk115.coy.R
import dev.dkk115.coy.core.Pairing
import dev.dkk115.coy.core.PairingEnd
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.BesideLine
import dev.dkk115.coy.ui.parts.CardShape
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.TopBar
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.largeText
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text

/** How the camera stands. */
enum class Sight {
    On,

    /** The phone has not let the app use it. */
    Asks,

    /** Nor will it ask the person again. */
    Refused,

    /** There is none, or it does not start. */
    Broken,
}

data class PairingActions(
    val leave: () -> Unit = {},
    /** Has the phone ask for the camera, or opens its settings. */
    val camera: () -> Unit = {},
    val cameraAgain: () -> Unit = {},
    /** Has the phone ask for the local network, or opens its settings. */
    val network: () -> Unit = {},
    val again: () -> Unit = {},
    val notes: () -> Unit = {},
    val done: () -> Unit = {},
    /** Opens the page of the phone's settings where USB tethering is turned on. */
    val tethering: () -> Unit = {},
)

/**
 * Connects a computer. One thing at a time: the camera, the six digits, the end. [networkRefused]: the phone does not ask for the local
 * network any more. [offersNotes]: the phone was not asked for notifications yet. [camera] draws what it sees. [cable]: USB tethering is on.
 * [byCable]: it opens with how to connect by cable.
 */
@Composable
fun PairingScreen(
    state: Pairing,
    sight: Sight,
    networkRefused: Boolean,
    offersNotes: Boolean,
    actions: PairingActions,
    modifier: Modifier = Modifier,
    cable: Boolean = false,
    byCable: Boolean = false,
    camera: @Composable (Modifier) -> Unit,
) {
    var plugging by rememberSaveable { mutableStateOf(byCable) }
    // Then the code is what is left.
    LaunchedEffect(cable) { if (cable) plugging = false }
    BackHandler(plugging && state is Pairing.Scanning) { plugging = false }
    Column(modifier.fillMaxSize().background(Coy.colors.sheet).windowInsetsPadding(WindowInsets.safeDrawing)) {
        val back = { if (plugging && state is Pairing.Scanning) plugging = false else actions.leave() }
        TopBar(text(R.string.connect_computer), text(R.string.back), back)
        when (state) {
            is Pairing.Scanning if plugging -> {
                ByCable(actions.tethering)
            }

            is Pairing.Scanning -> {
                when (sight) {
                    Sight.On -> {
                        Scanning(state.other, cable, { plugging = true }, camera)
                    }

                    Sight.Asks -> {
                        Page(Icons.Camera, text(R.string.pair_camera), text(R.string.pair_camera_why)) {
                            Act(text(R.string.go_on), actions.camera, Modifier.fillMaxWidth(), Look.Filled)
                        }
                    }

                    Sight.Refused -> {
                        Page(Icons.Camera, text(R.string.pair_camera), text(R.string.pair_camera_settings)) {
                            Act(text(R.string.phone_settings), actions.camera, Modifier.fillMaxWidth(), Look.Filled)
                        }
                    }

                    Sight.Broken -> {
                        Page(Icons.Alert, text(R.string.pair_camera_failed), text(R.string.pair_camera_failed_why), Coy.colors.warning) {
                            Act(text(R.string.try_again), actions.cameraAgain, Modifier.fillMaxWidth(), Look.Filled)
                        }
                    }
                }
            }

            Pairing.NeedsNetwork -> {
                val how = if (networkRefused) R.string.local_network_settings else R.string.local_network_why
                Page(Icons.Globe, text(R.string.local_network), text(how)) {
                    Act(text(if (networkRefused) R.string.phone_settings else R.string.go_on), actions.network, Modifier.fillMaxWidth(), Look.Filled)
                }
            }

            Pairing.Reaching -> {
                Reaching()
            }

            is Pairing.Comparing -> {
                Comparing(state.code, actions.leave)
            }

            is Pairing.Done -> {
                val name = state.computer.name
                Page(
                    Icons.Check,
                    text(R.string.pair_done, name),
                    text(R.string.pair_done_how),
                    Coy.colors.success,
                    text(R.string.notify_offer).takeIf { offersNotes },
                ) {
                    if (offersNotes) {
                        Act(text(R.string.notify_allow), actions.notes, Modifier.fillMaxWidth(), Look.Filled)
                        Act(text(R.string.not_now), actions.done, Modifier.fillMaxWidth())
                    } else {
                        Act(text(R.string.begin), actions.done, Modifier.fillMaxWidth(), Look.Filled)
                    }
                }
            }

            is Pairing.Over -> {
                val (what, how) = state.why.words()
                Page(Icons.Alert, text(what), text(how), Coy.colors.warning) {
                    Act(text(R.string.pair_scan_again), actions.again, Modifier.fillMaxWidth(), Look.Filled)
                    Act(text(R.string.close), actions.leave, Modifier.fillMaxWidth())
                }
            }
        }
    }
}

/** What happened, and what the person can do. */
private fun PairingEnd.words(): Pair<Int, Int> = when (this) {
    PairingEnd.Expired -> R.string.pair_expired to R.string.pair_new_code
    PairingEnd.Used -> R.string.pair_used to R.string.pair_new_code
    PairingEnd.Unreachable -> R.string.pair_unreachable to R.string.pair_unreachable_why
    PairingEnd.Refused -> R.string.pair_refused to R.string.pair_start_anew
    PairingEnd.TimedOut -> R.string.pair_timed_out to R.string.pair_new_code
    PairingEnd.Lost -> R.string.pair_lost to R.string.pair_lost_why
    PairingEnd.Cancelled -> R.string.pair_cancelled to R.string.pair_start_anew
    PairingEnd.Version -> R.string.pair_version to R.string.pair_version_why
    PairingEnd.HostFailed -> R.string.pair_host_failed to R.string.pair_host_failed_why
    PairingEnd.Key -> R.string.phone_key to R.string.pair_key_why
    PairingEnd.NotSaved -> R.string.pair_not_saved to R.string.pair_not_saved_why
    PairingEnd.Failed -> R.string.pair_failed to R.string.pair_new_code
}

/** One message with its buttons, where the thumb is. The message scrolls when the text is large, and the buttons stay. */
@Composable
private fun ColumnScope.Page(
    icon: ImageVector,
    title: String,
    how: String,
    tint: Color = Coy.colors.accent,
    more: String? = null,
    buttons: @Composable ColumnScope.() -> Unit,
) {
    Column(
        Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Edge, vertical = 16.dp),
        Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
        Alignment.CenterHorizontally,
    ) {
        Column(
            Modifier.widthIn(max = WIDTH).fillMaxWidth().semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
            Arrangement.spacedBy(10.dp),
        ) {
            Glyph(icon, Modifier.padding(bottom = 6.dp), size = 36.dp, tint = tint)
            Text(title, Modifier.semantics { heading() }, style = Type.page)
            Text(how, style = Type.reading.breaking)
            if (more != null) Text(more, Modifier.padding(top = 4.dp), color = Coy.colors.muted, style = Type.body.breaking)
        }
    }
    Foot(buttons)
}

@Composable
private fun ColumnScope.Foot(buttons: @Composable ColumnScope.() -> Unit) {
    Column(
        Modifier
            .align(Alignment.CenterHorizontally)
            .widthIn(max = WIDTH + Edge * 2)
            .fillMaxWidth()
            .padding(start = Edge, end = Edge, top = 8.dp, bottom = 20.dp),
        Arrangement.spacedBy(8.dp),
        content = buttons,
    )
}

private val WIDTH = 440.dp

@Composable
private fun ColumnScope.Scanning(other: Boolean, cable: Boolean, onCable: () -> Unit, camera: @Composable (Modifier) -> Unit) {
    val words = @Composable { place: Modifier ->
        Column(place, Arrangement.spacedBy(10.dp)) {
            // It has its place all the time, so that nothing moves under the eyes of someone who aims.
            Box(Modifier.heightIn(min = 24.dp).semantics { liveRegion = LiveRegionMode.Polite }) {
                if (other) Text(text(R.string.pair_other_code), color = Coy.colors.warning, style = Type.body.breaking)
            }
            Text(text(R.string.pair_where), style = Type.reading.breaking)
            if (cable) {
                Text(text(R.string.cable_on), color = Coy.colors.success, style = Type.body.breaking)
            } else {
                // Its words begin where the others do. What can be touched reaches further out.
                Act(text(R.string.by_cable), onCable, Modifier.offset(x = (-16).dp), Look.Bare)
            }
        }
    }
    BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
        if (maxWidth > maxHeight * 1.2f) {
            Row(
                Modifier.fillMaxSize().padding(horizontal = Edge, vertical = 12.dp),
                Arrangement.spacedBy(28.dp, Alignment.CenterHorizontally),
                Alignment.CenterVertically,
            ) {
                words(Modifier.weight(1f, fill = false).widthIn(max = WIDTH).verticalScroll(rememberScrollState()))
                View(Modifier.size(minOf(this@BoxWithConstraints.maxHeight - 24.dp, WIDTH)), camera)
            }
        } else {
            // The camera comes first and is always in sight as a whole. The words below it scroll when they are large.
            val side = minOf(maxWidth - Edge * 2, WIDTH, maxOf(maxHeight * (if (largeText) 0.52f else 0.62f), 200.dp))
            Column(
                Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = Edge, vertical = 12.dp),
                Arrangement.spacedBy(10.dp),
                Alignment.CenterHorizontally,
            ) {
                View(Modifier.size(side), camera)
                words(Modifier.widthIn(max = WIDTH).fillMaxWidth())
            }
        }
    }
}

/** How the phone is connected without a network in common (ADR 0043). */
@Composable
private fun ColumnScope.ByCable(onTethering: () -> Unit) {
    Column(
        Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Edge, vertical = 16.dp),
        Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
        Alignment.CenterHorizontally,
    ) {
        Column(Modifier.widthIn(max = WIDTH).fillMaxWidth(), Arrangement.spacedBy(18.dp)) {
            Text(text(R.string.by_cable), Modifier.semantics { heading() }, style = Type.page)
            listOf(R.string.cable_plug, R.string.cable_turn_on, R.string.cable_scan).forEachIndexed { place, step ->
                Row(Modifier.semantics(mergeDescendants = true) {}, Arrangement.spacedBy(12.dp)) {
                    BesideLine(Type.reading) {
                        Box(Modifier.size(24.dp).clip(CircleShape).background(Coy.colors.plate), Alignment.Center) {
                            Text("${place + 1}", color = Coy.colors.muted, style = Type.label)
                        }
                    }
                    Text(text(step), style = Type.reading.breaking)
                }
            }
            Text(text(R.string.cable_cost), color = Coy.colors.muted, style = Type.body.breaking)
        }
    }
    Foot { Act(text(R.string.cable_open), onTethering, Modifier.fillMaxWidth(), Look.Filled) }
}

/** What the camera sees, with the corners of a frame that the code belongs in. */
@Composable
private fun View(modifier: Modifier, camera: @Composable (Modifier) -> Unit) {
    Box(modifier.clip(CardShape).background(Color.Black)) {
        camera(
            Modifier.fillMaxSize().drawWithContent {
                drawContent()
                val frame = Rect(Offset.Zero, size).deflate(size.minDimension * 0.14f)
                val arm = frame.width * 0.17f
                val round = CornerRadius(16.dp.toPx())
                val line = Path().apply { addRoundRect(androidx.compose.ui.geometry.RoundRect(frame, round)) }
                for (corner in listOf(frame.topLeft, frame.topRight, frame.bottomLeft, frame.bottomRight)) {
                    val reach = Size(arm * 2, arm * 2)
                    val at = Offset(corner.x - arm, corner.y - arm)
                    clipRect(at.x, at.y, at.x + reach.width, at.y + reach.height) {
                        drawPath(line, Color.White, style = Stroke(3.5.dp.toPx(), cap = StrokeCap.Round))
                    }
                }
            },
        )
    }
}

@Composable
private fun ColumnScope.Reaching() {
    Box(Modifier.weight(1f).fillMaxWidth().padding(Edge), Alignment.Center) {
        Row(Modifier.semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite }, Arrangement.spacedBy(10.dp)) {
            BesideLine(Type.reading) { WorkingMark() }
            Text(text(R.string.pair_reaching), style = Type.reading.breaking)
        }
    }
}

/** The person goes to the computer with this in their hand: it stays lit, and can be read from an arm's length. */
@Composable
private fun ColumnScope.Comparing(code: String, onLeave: () -> Unit) {
    val colors = Coy.colors
    Column(
        Modifier.weight(1f).fillMaxWidth().keepScreenOn().verticalScroll(rememberScrollState()).padding(horizontal = Edge, vertical = 16.dp),
        Arrangement.spacedBy(20.dp, Alignment.CenterVertically),
        Alignment.CenterHorizontally,
    ) {
        Column(Modifier.widthIn(max = WIDTH).fillMaxWidth(), Arrangement.spacedBy(20.dp)) {
            Text(text(R.string.pair_compare), Modifier.semantics { heading() }, style = Type.page)
            Box(
                Modifier
                    .fillMaxWidth()
                    .clip(CardShape)
                    .background(colors.plate)
                    // Digit by digit, as they stand on the other screen, and not as a number of six hundred thousand.
                    .semantics {
                        contentDescription = code.toList().joinToString(", ")
                        liveRegion = LiveRegionMode.Assertive
                    }.heightIn(min = TouchSize * 2)
                    .padding(horizontal = 14.dp, vertical = 18.dp),
                Alignment.Center,
            ) {
                BasicText(
                    code.chunked(code.length / 2).joinToString("\u2002"),
                    style =
                        Type.page.copy(
                            color = colors.text,
                            fontFamily = Type.mono,
                            fontWeight = FontWeight.Normal,
                            letterSpacing = 0.04.em,
                            textAlign = TextAlign.Center,
                            lineHeight = 1.1.em,
                        ),
                    maxLines = 1,
                    autoSize = TextAutoSize.StepBased(minFontSize = 24.sp, maxFontSize = 60.sp, stepSize = 2.sp),
                )
            }
            Text(text(R.string.pair_compare_how), style = Type.reading.breaking)
        }
    }
    Foot { Act(text(R.string.cancel), onLeave, Modifier.fillMaxWidth()) }
}
