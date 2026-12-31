package dev.dkk115.coy.ui.conversation

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Damage
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.BesideLine
import dev.dkk115.coy.ui.parts.Card
import dev.dkk115.coy.ui.parts.Confirming
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.rememberNow
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.dayAndTime
import dev.dkk115.coy.words.text

// A conversation whose stored record is damaged. The rules and the words are the desktop's (`shell/damaged.rs`).

/** How far this phone is with what it has asked for. After [Done] the word that nothing is damaged any more is still on its way. */
enum class Mending { UnderWay, Done, Failed }

@Immutable
data class DamageActions(val repair: () -> Unit = {}, val goOnInCopy: () -> Unit = {})

/** Stands in the place of the field: nothing can be sent there. */
@Composable
internal fun DamageCard(damage: Damage, mending: Mending?, there: Boolean, actions: DamageActions, modifier: Modifier = Modifier) {
    var asks by rememberSaveable { mutableStateOf(false) }
    val busy = mending == Mending.UnderWay || mending == Mending.Done
    if (asks && damage.repairable && !busy) RepairQuestion(damage, actions.repair) { asks = false }
    val how =
        when {
            mending == Mending.Failed -> if (damage.repairable) R.string.repair_failed else R.string.branch_refused
            damage.repairable -> R.string.damaged_until
            else -> R.string.damaged_for_good
        }
    Card(modifier.semantics { liveRegion = LiveRegionMode.Polite }) {
        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                BesideLine(Type.entry) { Glyph(Icons.Alert, tint = Coy.colors.warning) }
                Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
                    Text(text(R.string.damaged), style = Type.entry.breaking)
                    Text(text(how), color = Coy.colors.muted, style = Type.body.breaking)
                }
            }
            val label = if (damage.repairable) R.string.repair else R.string.continue_in_copy
            Act(text(label), { if (damage.repairable) asks = true else actions.goOnInCopy() }, Modifier.fillMaxWidth(), Look.Tinted, enabled = there && !busy)
        }
    }
}

@Composable
private fun RepairQuestion(damage: Damage, onRepair: () -> Unit, onClose: () -> Unit) {
    val now = rememberNow()
    val until = damage.keptUntil?.let { LocalResources.current.dayAndTime(it, now) }
    val what = if (until == null) text(R.string.repair_from_damage) else text(R.string.repair_from_time, until)
    val repair = {
        onClose()
        onRepair()
    }
    Confirming(text(R.string.repair_conversation), what, text(R.string.repair), repair, onClose, danger = false)
}
