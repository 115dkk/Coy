package dev.dkk115.coy.ui.conversation

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.PieceState
import dev.dkk115.coy.model.Stage
import dev.dkk115.coy.model.Turn
import dev.dkk115.coy.store.Piece
import dev.dkk115.coy.ui.files.part
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.IconAct
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Line
import dev.dkk115.coy.ui.parts.Pressable
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.withoutDisguise
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.percent
import dev.dkk115.coy.words.stageWords
import dev.dkk115.coy.words.text

/** A file of the message that is being written, and how it stands. [turn]: what has to be done for it to go on. */
@Immutable
data class ShownPiece(val piece: Piece, val state: PieceState, val turn: Turn = Turn.Nobody)

/** The files at the field for a message. [metered]: they go over mobile data. */
@Immutable
data class FieldFiles(
    val pieces: List<ShownPiece>,
    val metered: Boolean,
    /** The computer is. */
    val there: Boolean,
    val pick: () -> Unit,
    val drop: (String) -> Unit,
    /** Shows what becomes of the files. */
    val show: () -> Unit,
)

/** What can be put to a message. [opens]: with its menu open. */
@Composable
internal fun Plus(files: FieldFiles, modifier: Modifier = Modifier, opens: Boolean = false) {
    val colors = Coy.colors
    var open by remember { mutableStateOf(opens) }
    Box(modifier) {
        IconAct(Icons.Plus, text(R.string.add_to_message), { open = true }, tint = colors.muted)
        DropdownMenu(
            open,
            { open = false },
            shape = RoundedCornerShape(16.dp),
            containerColor = if (colors.dark) colors.layer2 else colors.base,
            border = BorderStroke(1.dp, colors.border),
        ) {
            Line(
                text(R.string.file),
                Modifier.widthIn(min = 220.dp, max = 300.dp),
                under = text(if (files.metered) R.string.file_into_folder_metered else R.string.file_into_folder),
                icon = Icons.File,
                leads = false,
            ) {
                open = false
                files.pick()
            }
        }
    }
}

/** The files of the message, each of which can be taken out again. */
@Composable
internal fun PieceRow(files: FieldFiles) {
    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(start = 12.dp, end = 12.dp, top = 12.dp),
        Arrangement.spacedBy(8.dp),
    ) {
        files.pieces.take(SHOWN).forEach { PieceChip(it, files) }
        if (files.pieces.size > SHOWN) {
            Text("+${files.pieces.size - SHOWN}", Modifier.align(Alignment.CenterVertically), color = Coy.colors.muted, style = Type.meta)
        }
    }
}

/** Behind that a row to be pushed through helps nobody. */
private const val SHOWN = 12

@Composable
private fun PieceChip(shown: ShownPiece, files: FieldFiles) {
    val colors = Coy.colors
    val resources = LocalResources.current
    val shape = RoundedCornerShape(14.dp)
    val state = shown.state
    val name = withoutDisguise(shown.piece.name.ifEmpty { text(R.string.file) })
    val says =
        when (state) {
            PieceState.There -> {
                null
            }

            is PieceState.Lost -> {
                text(R.string.note_file_lost_going)
            }

            is PieceState.Going -> {
                val file = state.file
                when {
                    file == null -> text(R.string.files_preparing)

                    // The page of the files has the question, and a tap leads there.
                    shown.turn == Turn.Ask -> text(R.string.files_paused)

                    file.stage == Stage.Moving && shown.turn == Turn.Nobody -> resources.percent(part(file.held, file.size))

                    else -> resources.stageWords(file.stage, comes = false, files.there, awaitsWifi = shown.turn == Turn.AwaitsWifi)
                }
            }
        }
    Row(Modifier.clip(shape).background(colors.plate).border(1.dp, colors.borderMuted, shape), verticalAlignment = Alignment.CenterVertically) {
        Pressable(files.show, says = text(R.string.files_title)) {
            Row(Modifier.heightIn(min = 48.dp).padding(start = 12.dp, top = 6.dp, bottom = 6.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                when (state) {
                    PieceState.There -> {
                        Glyph(Icons.File, size = 18.dp, tint = colors.muted)
                    }

                    is PieceState.Lost -> {
                        Glyph(Icons.Alert, size = 18.dp, tint = colors.warning)
                    }

                    is PieceState.Going -> {
                        if (state.file == null || (state.file.stage == Stage.Moving && shown.turn == Turn.Nobody)) {
                            WorkingMark(size = 16.dp)
                        } else {
                            Glyph(Icons.Clock, size = 18.dp, tint = colors.muted)
                        }
                    }
                }
                Column(Modifier.widthIn(max = 190.dp)) {
                    Text(name, style = Type.label, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
                    if (says != null) {
                        Text(
                            says,
                            color = if (state is PieceState.Lost) colors.warning else colors.muted,
                            style = Type.meta,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
        }
        IconAct(Icons.Close, "${text(R.string.take_out)}, $name", { files.drop(shown.piece.id) }, tint = colors.muted, iconSize = 18.dp)
    }
}
