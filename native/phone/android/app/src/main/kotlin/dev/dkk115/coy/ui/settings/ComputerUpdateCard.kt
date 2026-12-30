package dev.dkk115.coy.ui.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.ComputerUpdate
import dev.dkk115.coy.model.ComputerUpdate.Act
import dev.dkk115.coy.model.ComputerUpdate.Stand
import dev.dkk115.coy.model.ComputerUpdate.Trouble
import dev.dkk115.coy.model.ComputerUpdate.WaitsFor
import dev.dkk115.coy.ui.files.Bar
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Card
import dev.dkk115.coy.ui.parts.Confirming
import dev.dkk115.coy.ui.parts.Group
import dev.dkk115.coy.ui.parts.Line
import dev.dkk115.coy.ui.parts.Lines
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.counted
import dev.dkk115.coy.words.text

/** The versions of the Coy on a computer, as the phone has them told. */
data class ComputerUpdating(
    val update: ComputerUpdate,
    /** When the computer asked GitHub last, in words. */
    val asked: String? = null,
    /** It is not there at the moment. What it said last still stands here, and nothing can be asked of it. */
    val away: Boolean = false,
    /** It has gone because it was asked to: that is no broken connection. */
    val restarting: Boolean = false,
    /** What was pressed last did not reach the computer, or it did not do it. */
    val refused: Boolean = false,
)

/** The same of the computer [id], for the page where those of all of them stand together. */
data class NamedUpdating(val id: String, val name: String, val updating: ComputerUpdating)

/** All that there is to say and to do about the versions on a computer, on its page. Nothing where a build has no next version. */
@Composable
internal fun ComputerUpdateGroup(updating: ComputerUpdating, act: (Act) -> Unit) {
    val update = updating.update
    if (update.stand == Stand.NoRelease || update.stand == Stand.Unknown) return
    Group(text(R.string.updates)) {
        ComputerUpdateCard(updating, act)
        if (update.news == null) {
            val words =
                when (update.stand) {
                    Stand.Looking -> R.string.update_asking
                    Stand.Newest -> R.string.update_newest
                    Stand.Off -> R.string.pc_update_off
                    else -> R.string.update_unasked
                }
            val said = if (update.trouble == Trouble.Offline) R.string.pc_update_unreachable else words
            val asked = updating.asked?.takeIf { update.stand == Stand.Newest }?.let { text(R.string.update_asked_at, it) }
            val can = Act.Check in update.acts && !updating.away
            if (can || update.stand == Stand.Looking) {
                Lines(
                    {
                        Line(
                            text(R.string.update_check),
                            under = text(said),
                            more = asked,
                            leads = false,
                            busy = update.stand == Stand.Looking,
                        ) { act(Act.Check) }
                    },
                )
            } else {
                Lines({ Line(text(said), under = asked) })
            }
        }
    }
}

/** The version that a computer does not run yet, how far it is, and the one press that takes it. [name]: whose it is, where several stand together. */
@Composable
internal fun ComputerUpdateCard(updating: ComputerUpdating, act: (Act) -> Unit, name: String? = null) {
    val update = updating.update
    val version = update.news ?: return
    val colors = Coy.colors
    var asks by rememberSaveable { mutableStateOf(false) }
    val restarting = updating.restarting
    Card(Modifier.semantics { liveRegion = LiveRegionMode.Polite }) {
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(if (name == null) text(R.string.update_version, version) else text(R.string.pc_update_version, version, name), style = Type.entry.breaking)
                if (!restarting && update.stand != Stand.Installing) {
                    said(update)?.let { Text(it, color = colors.muted, style = Type.body.breaking) }
                }
            }
            if (update.stand == Stand.Downloading) Bar((update.percent ?: 0) / 100f)
            if (restarting || update.stand == Stand.Installing) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    WorkingMark(size = 15.dp, color = colors.muted)
                    Text(
                        text(if (restarting) R.string.pc_update_restarting else R.string.pc_update_installing),
                        color = colors.muted,
                        style = Type.body.breaking,
                    )
                }
            }
            warned(update, updating.refused)?.takeUnless { restarting }?.let { Text(it, color = colors.warning, style = Type.body.breaking) }
            if (!updating.away) {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (Act.Update in update.acts) Act(text(R.string.update_now), { act(Act.Update) }, look = Look.Tinted)
                    if (Act.Restart in update.acts) Act(text(R.string.pc_restart), { act(Act.Restart) }, look = Look.Tinted)
                    if (Act.RestartNow in update.acts) Act(text(R.string.pc_restart_now), { asks = true })
                    if (Act.Stop in update.acts) {
                        Act(text(if (update.stand == Stand.Downloading) R.string.stop else R.string.cancel), { act(Act.Stop) })
                    }
                }
            }
        }
    }
    val can = Act.RestartNow in update.acts && !updating.away
    // What was asked about has ended by itself, and the question does not come back with the next task.
    LaunchedEffect(can) { if (!can) asks = false }
    if (asks && can) {
        val what =
            listOfNotNull(
                update.tasks.takeIf { it > 0 }?.let { counted(R.plurals.pc_restart_tasks, it) },
                update.commands.takeIf { it > 0 }?.let { counted(R.plurals.pc_restart_commands, it) },
            )
        Confirming(text(R.string.pc_restart_now), what.joinToString(" "), text(R.string.pc_restart), {
            asks = false
            act(Act.RestartNow)
        }, onClose = { asks = false })
    }
}

/** What happens next, or what it waits for. */
@Composable
private fun said(update: ComputerUpdate): String? = when (update.stand) {
    Stand.Offered -> text(if (update.tasks > 0 || update.commands > 0) R.string.pc_update_how_tasks else R.string.pc_update_how)
    Stand.Downloading -> text(R.string.pc_update_percent, "${update.percent ?: 0}")
    Stand.Ready -> text(if (update.restarts) update.waitsFor.words else R.string.pc_update_ready)
    Stand.NeedsRights -> text(R.string.pc_update_rights)
    Stand.ByHand -> text(R.string.pc_update_by_hand)
    Stand.Unproven -> text(R.string.pc_update_unproven)
    else -> null
}

private val WaitsFor?.words
    get() =
        when (this) {
            WaitsFor.Tasks -> R.string.pc_update_wait_tasks
            WaitsFor.Answer -> R.string.pc_update_wait_answer
            WaitsFor.Commands -> R.string.pc_update_wait_commands
            WaitsFor.Keys -> R.string.pc_update_wait_keys
            WaitsFor.Files -> R.string.pc_update_wait_files
            WaitsFor.Core, null -> R.string.pc_update_wait_core
        }

@Composable
private fun warned(update: ComputerUpdate, refused: Boolean): String? = when {
    refused -> text(R.string.pc_update_refused)
    update.trouble == Trouble.Offline -> text(R.string.pc_update_offline)
    update.trouble == Trouble.NoRoom -> text(R.string.pc_update_no_room)
    update.trouble == Trouble.Refused && update.stand != Stand.ByHand -> text(R.string.pc_update_failed)
    else -> null
}
