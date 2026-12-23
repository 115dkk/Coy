package dev.dkk115.coy.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.core.BookTrouble
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.CoyMark
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.TroubleCard
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text

/** The first page of an app that knows no computer yet: what Coy is, and the way to a computer. [trouble]: why it knows none any more. */
@Composable
fun WelcomeScreen(onConnect: () -> Unit, modifier: Modifier = Modifier, trouble: BookTrouble? = null, onTroubleRead: () -> Unit = {}) {
    val colors = Coy.colors
    Column(
        modifier.fillMaxSize().background(colors.sheet).windowInsetsPadding(WindowInsets.safeDrawing).verticalScroll(rememberScrollState()).padding(Edge),
        Arrangement.spacedBy(14.dp, Alignment.CenterVertically),
        Alignment.CenterHorizontally,
    ) {
        Column(Modifier.widthIn(max = 480.dp).fillMaxWidth(), Arrangement.spacedBy(14.dp)) {
            if (trouble != null) TroubleCard(trouble, onTroubleRead, Modifier.padding(bottom = 18.dp))
            CoyMark(Modifier.padding(bottom = 6.dp).size(44.dp))
            Text(text(R.string.welcome), Modifier.semantics { heading() }, style = Type.page)
            Text(text(R.string.welcome_what), style = Type.reading.breaking)
            // Without the file there is nowhere to write a new computer down.
            if (trouble == null || trouble == BookTrouble.Damaged) {
                Act(text(R.string.connect_computer), onConnect, Modifier.fillMaxWidth().padding(top = 10.dp), Look.Filled)
            }
        }
    }
}
