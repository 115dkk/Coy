package dev.dkk115.coy.ui.settings

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Setting
import dev.dkk115.coy.model.SettingChange
import dev.dkk115.coy.model.SettingKind
import dev.dkk115.coy.ui.conversation.Field
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Hairline
import dev.dkk115.coy.ui.parts.IconAct
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.TopBar
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.largeText
import dev.dkk115.coy.ui.parts.roomOverKeyboard
import dev.dkk115.coy.ui.parts.withText
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text
import dev.dkk115.coy.ui.parts.Column as ReadingColumn

/** So high is the screen over the keyboard where a meaning has room beside the text. */
private val ROOM = 520.dp

/**
 * A text of many lines, on a page of its own with the keyboard. It is saved at the top, and left without that only after a question. [refused]:
 * the computer did not take what was typed; it is there again. [whose]: the line under the title.
 *
 * The text scrolls within the field and is broken as it comes, so that a letter in one of twenty thousand costs what it does in a short one.
 */
@Composable
internal fun Editor(
    setting: Setting,
    kind: SettingKind.Written,
    refused: NotTaken?,
    whose: String,
    onSave: (String) -> Unit,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = Coy.colors
    val holds = kind.holds
    val field = rememberTextFieldState((refused?.change as? SettingChange.Text)?.text ?: holds)
    val changed by remember(field, holds) { derivedStateOf { !field.text.contentEquals(holds) } }
    var leaving by rememberSaveable { mutableStateOf(false) }
    val leave = { if (changed) leaving = true else onClose() }
    val save = { onSave(field.text.toString()) }
    BackHandler(onBack = leave)
    Column(modifier.fillMaxSize().background(colors.sheet).windowInsetsPadding(WindowInsets.safeDrawing), horizontalAlignment = Alignment.CenterHorizontally) {
        TopBar(
            text(setting.title),
            text(R.string.back),
            leave,
            under = { Text(whose, color = colors.muted, style = Type.meta, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        ) {
            // Beside a large title there is no room for the word.
            if (largeText) {
                val ink = if (changed) colors.onFill else colors.muted
                IconAct(Icons.Check, text(R.string.save), save, enabled = changed, tint = ink, plate = if (changed) colors.fill else colors.plate)
            } else {
                Act(text(R.string.save), save, Modifier.padding(end = 6.dp), Look.Filled, enabled = changed)
            }
        }
        Hairline()
        Column(Modifier.widthIn(max = ReadingColumn).weight(1f).fillMaxWidth()) {
            // Over the keyboard the text comes first. What it means and why it was not taken stood on the page.
            if (roomOverKeyboard(ROOM.withText())) {
                setting.under?.let {
                    Text(
                        text(it),
                        Modifier.padding(horizontal = Edge).padding(top = 14.dp),
                        color = colors.muted,
                        style = Type.body.breaking,
                    )
                }
            }
            refused?.takeIf { roomOverKeyboard() }?.let { Wrong(it.why, Modifier.padding(horizontal = Edge).padding(top = 14.dp)) }
            Field(
                field,
                kind.hint?.let { text(it) }.orEmpty(),
                Modifier.weight(1f).fillMaxWidth().takesKeys(),
                highest = Dp.Infinity,
                onSend = { if (changed) save() },
                name = text(setting.title),
                around = PaddingValues(horizontal = Edge, vertical = 14.dp),
                style = typed(kind.code),
                keyboard = keysFor(kind.code),
            )
            kind.usual?.let { usual ->
                val same by remember(field, usual) { derivedStateOf { field.text.contentEquals(usual) } }
                Hairline()
                Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 2.dp)) {
                    Act(text(R.string.reset_default), { field.setTextAndPlaceCursorAtEnd(usual) }, look = Look.Bare, enabled = !same)
                }
            }
        }
    }
    if (leaving) Discarding(onClose) { leaving = false }
}
