package dev.dkk115.coy.ui.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.BasicAlertDialog
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.From
import dev.dkk115.coy.ui.conversation.Field
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Choices
import dev.dkk115.coy.ui.parts.Group
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Line
import dev.dkk115.coy.ui.parts.Lines
import dev.dkk115.coy.ui.parts.LinkWords
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.Notice
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.words
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text

/** What is known of a computer. [words]: how it stands when it is not simply there. The times are words already. */
data class ComputerFacts(
    val name: String,
    val words: LinkWords?,
    val version: String?,
    val lastThere: String?,
    val firstConnected: String?,
    /** Another code has to be read before it is there again. */
    val mustPair: Boolean = false,
    val from: From = From.Home,
)

data class ComputerActions(
    val back: () -> Unit = {},
    val rename: (String) -> Unit = {},
    val again: () -> Unit = {},
    val connect: () -> Unit = {},
    val files: () -> Unit = {},
    val remove: () -> Unit = {},
)

/** One computer. [name]: the field with its name. [asks]: the page opens with the question whether it is to be removed. */
@Composable
fun ComputerScreen(facts: ComputerFacts, name: TextFieldState, actions: ComputerActions, modifier: Modifier = Modifier, asks: Boolean = false) {
    var removing by rememberSaveable { mutableStateOf(asks) }
    val colors = Coy.colors
    SettingsPage(facts.name, actions.back, modifier) {
        facts.words?.takeIf { !it.trying }?.let {
            val button =
                when {
                    facts.mustPair -> text(R.string.connect_computer)
                    it.again -> text(R.string.connect_again)
                    else -> null
                }
            Notice(it.what, it.how, button = button, onClick = if (facts.mustPair) actions.connect else actions.again)
        }
        Group(text(R.string.name)) {
            val label = text(R.string.name)
            Field(
                name,
                facts.name,
                Modifier
                    .fillMaxWidth()
                    .border(1.dp, colors.border, RoundedCornerShape(14.dp))
                    .padding(14.dp)
                    .semantics { contentDescription = label },
            )
            // An empty one goes back to what the computer calls itself.
            if (name.text.toString().trim() !=
                facts.name
            ) {
                Act(text(R.string.save), { actions.rename(name.text.toString()) }, Modifier.fillMaxWidth(), Look.Tinted)
            }
        }
        // While it is tried, that is how it stands. What is wrong stands above.
        val state = if (facts.words == null) text(facts.from.words) else facts.words.what.takeIf { facts.words.trying }
        val lines =
            listOf(
                state to null,
                text(R.string.last_there).takeIf { facts.lastThere != null } to facts.lastThere,
                text(R.string.version_there).takeIf { facts.version != null } to facts.version,
                text(R.string.first_connected).takeIf { facts.firstConnected != null } to facts.firstConnected,
            )
        Lines(*lines.mapNotNull { (name, value) -> name?.let { @Composable { Line(it, under = value) } } }.toTypedArray())
        Lines({ Line(text(R.string.files_title), under = text(R.string.files_of_computer), icon = Icons.File, onClick = actions.files) })
        Lines({ Line(text(R.string.remove_computer), tint = colors.danger, leads = false, onClick = { removing = true }) })
    }
    if (removing) Removing(facts.name, actions.remove) { removing = false }
}

/** Asked once: what was typed for it is gone after that. */
@Composable
private fun Removing(computer: String, onRemove: () -> Unit, onClose: () -> Unit) {
    val colors = Coy.colors
    val shape = RoundedCornerShape(24.dp)
    BasicAlertDialog(onClose) {
        Column(
            Modifier
                .padding(20.dp)
                .widthIn(max = 420.dp)
                .fillMaxWidth()
                .clip(shape)
                .background(if (colors.dark) colors.band else colors.base)
                .border(1.dp, colors.borderMuted, shape)
                .padding(20.dp),
            Arrangement.spacedBy(16.dp),
        ) {
            Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp)) {
                Text(text(R.string.remove_computer_ask), Modifier.semantics { heading() }, style = Type.title)
                Text(text(R.string.remove_computer_what, computer), color = colors.muted, style = Type.body.breaking)
            }
            Choices(ranked = false) {
                Act(text(R.string.cancel), onClose)
                Act(text(R.string.remove), onRemove, look = Look.Danger)
            }
        }
    }
}
