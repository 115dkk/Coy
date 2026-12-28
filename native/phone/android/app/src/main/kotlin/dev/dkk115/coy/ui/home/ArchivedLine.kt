package dev.dkk115.coy.ui.home

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalAccessibilityManager
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.store.Archived
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Fact
import dev.dkk115.coy.ui.parts.Facts
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.largeText
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text
import kotlinx.coroutines.delay

/** How long it stands there. Somebody who has the screen read to them, or needs longer to reach it, has Android's setting for that. */
private const val STANDS = 8_000L

/** What has been archived just now, over the field, with the button that brings it back. */
@Composable
internal fun ArchivedLine(one: Archived, onBack: () -> Unit, onSeen: () -> Unit, modifier: Modifier = Modifier) {
    val colors = Coy.colors
    val patient = LocalAccessibilityManager.current
    LaunchedEffect(one) {
        delay(patient?.calculateRecommendedTimeoutMillis(STANDS, containsText = true, containsControls = true) ?: STANDS)
        onSeen()
    }
    val state =
        when (one.state) {
            Archived.State.Done -> Fact(text(R.string.archived), colors.text)
            Archived.State.Refused -> Fact(text(R.string.archive_refused), colors.danger)
            Archived.State.Returning -> Fact(text(R.string.archive_returning), colors.text)
            Archived.State.Kept -> Fact(text(R.string.archive_kept), colors.danger)
        }
    Row(
        modifier.fillMaxWidth().heightIn(min = TouchSize).padding(start = Edge, end = 8.dp).semantics { liveRegion = LiveRegionMode.Polite },
        Arrangement.spacedBy(8.dp),
        Alignment.CenterVertically,
    ) {
        Box(Modifier.weight(1f)) {
            Facts(listOf(state, Fact(one.title, givesWay = true)), color = colors.muted, style = Type.body, lines = if (largeText) 2 else 1)
        }
        when (one.state) {
            Archived.State.Done, Archived.State.Kept -> Act(text(R.string.undo), onBack, look = Look.Bare)
            Archived.State.Returning -> WorkingMark(Modifier.padding(end = 12.dp), size = 14.dp)
            Archived.State.Refused -> Unit
        }
    }
}

/** Says for a while which [version] the app has just been updated to. */
@Composable
internal fun RenewedLine(version: String, onSeen: () -> Unit, modifier: Modifier = Modifier) {
    val patient = LocalAccessibilityManager.current
    LaunchedEffect(version) {
        delay(patient?.calculateRecommendedTimeoutMillis(STANDS, containsText = true) ?: STANDS)
        onSeen()
    }
    Box(
        modifier.fillMaxWidth().heightIn(min = TouchSize).padding(horizontal = Edge).semantics { liveRegion = LiveRegionMode.Polite },
        Alignment.CenterStart,
    ) { Text(text(R.string.update_done, version), style = Type.body.breaking) }
}
