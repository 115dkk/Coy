package dev.dkk115.coy.ui.conversation

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Run
import dev.dkk115.coy.ui.parts.Confirming
import dev.dkk115.coy.ui.parts.Fact
import dev.dkk115.coy.ui.parts.Facts
import dev.dkk115.coy.ui.parts.IconAct
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.rememberNow
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.elapsed
import dev.dkk115.coy.words.text

/** The runs of ultracode that the person has ended here, until the computer says so. */
@Immutable
data class RunsAsked(
    val stopping: Set<String> = emptySet(),
    /** The one that could not be ended. */
    val refused: String? = null,
)

/** More of them have no room over the field. */
private const val SEEN = 3

/**
 * The runs of ultracode that go on, a line each: what the run is called, how many of its agents are done, how long it has taken, and a button
 * that ends it. A run outlives the turn that has begun it, and then nothing else in the conversation moves. The desktop has the same in
 * `run_strip.rs`.
 */
@Composable
internal fun RunLines(runs: List<Run>, asked: RunsAsked, onStop: (String) -> Unit, modifier: Modifier = Modifier) {
    val now = rememberNow()
    var ends by remember { mutableStateOf<Run?>(null) }
    val resources = LocalResources.current
    val colors = Coy.colors
    Column(modifier.fillMaxWidth()) {
        runs.take(SEEN).forEach { run ->
            val stops = run.id in asked.stopping
            Row(Modifier.fillMaxWidth().heightIn(min = TouchSize).padding(start = 10.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                WorkingMark(size = 14.dp)
                val far = if (run.of > 0) Fact("${run.done}/${run.of}", heard = text(R.string.run_agents, run.done, run.of)) else null
                val failed = if (run.failed > 0) Fact(text(R.string.run_failed, run.failed), colors.warning) else null
                val state =
                    when {
                        asked.refused == run.id -> listOf(Fact(text(R.string.run_not_stopped), colors.danger))
                        stops -> listOf(Fact(text(R.string.run_stopping)))
                        else -> listOfNotNull(far, failed, Fact(resources.elapsed(now - run.since)))
                    }
                Box(Modifier.weight(1f)) {
                    Facts(listOf(Fact(run.name, colors.text, givesWay = true)) + state, color = colors.muted, style = Type.meta, lines = 1)
                }
                IconAct(Icons.Stop, text(R.string.run_stop, run.name), { ends = run }, enabled = !stops, tint = colors.muted)
            }
        }
    }
    // One press ends the work of many agents.
    ends?.let { run ->
        Confirming(
            text(R.string.run_stop_ask),
            text(R.string.run_stop_what, run.name),
            text(R.string.stop),
            {
                ends = null
                onStop(run.id)
            },
            { ends = null },
        )
    }
}
