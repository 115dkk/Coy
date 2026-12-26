package dev.dkk115.coy.ui.conversation

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.indication
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.PieceState
import dev.dkk115.coy.model.Stage
import dev.dkk115.coy.model.Turn
import dev.dkk115.coy.store.Inside
import dev.dkk115.coy.store.Piece
import dev.dkk115.coy.ui.files.part
import dev.dkk115.coy.ui.parts.BesideLine
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.IconAct
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Pressable
import dev.dkk115.coy.ui.parts.Shot
import dev.dkk115.coy.ui.parts.ShotAt
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.withoutDisguise
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.percent
import dev.dkk115.coy.words.stageWords
import dev.dkk115.coy.words.text

/** What goes with the message that is being written. [state] and [turn] are those of a file: how it stands, and what it waits for. */
@Immutable
data class ShownPiece(val piece: Piece, val state: PieceState, val turn: Turn = Turn.Nobody) {
    /** A picture that cannot go is shown all the same, and the message goes without it. */
    val goes: Boolean get() = piece.inside?.state != Inside.State.Unreadable && piece.inside?.state != Inside.State.TooLarge
}

/** What lies at the field for a message, and how more comes to it. */
@Immutable
data class FieldFiles(
    val pieces: List<ShownPiece>,
    /** The computer is there. */
    val there: Boolean,
    /** Where the files go, in a line under the choice of them. */
    val where: String,
    val drop: (String) -> Unit,
    /** Shows what becomes of the files; null while none of them is on its way. */
    val show: (() -> Unit)?,
    val add: Adding,
)

private val SIDE = 64.dp

/** So far a round cross stands over the corner of its picture. */
private val OUT = 6.dp

/**
 * What goes with the message: the pictures first, then the files, as high as those. Each can be taken out again. [short]: there is no room for
 * a word on what stays behind, whose picture says it alone. [beside]: what stands under the text elsewhere.
 */
@Composable
internal fun PieceRow(files: FieldFiles, short: Boolean = false, beside: (@Composable (oneLine: Boolean) -> Unit)? = null) {
    val (pictures, others) = files.pieces.partition { it.piece.inside != null }
    Column(Modifier.fillMaxWidth()) {
        Row(
            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(start = 12.dp, end = 12.dp, top = 12.dp - OUT),
            Arrangement.spacedBy(8.dp),
            Alignment.Bottom,
        ) {
            pictures.forEachIndexed { at, one -> Picture(one.piece, text(R.string.photo, "${at + 1}")) { files.drop(one.piece.id) } }
            others.take(SHOWN).forEach { PieceChip(it, files, if (pictures.isEmpty()) TouchSize else SIDE) }
            if (others.size > SHOWN) {
                Text("+${others.size - SHOWN}", Modifier.align(Alignment.CenterVertically), color = Coy.colors.muted, style = Type.meta)
            }
            if (beside != null) Box(Modifier.align(Alignment.CenterVertically).padding(start = 4.dp)) { beside(true) }
        }
        if (short) return
        val left = pictures.filter { !it.goes }.mapTo(LinkedHashSet()) { it.piece.inside?.state }
        left.forEach { state ->
            Row(
                Modifier.padding(start = 14.dp, end = 14.dp, top = 8.dp).semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
                Arrangement.spacedBy(6.dp),
            ) {
                BesideLine(Type.meta) { Glyph(Icons.Alert, size = 15.dp, tint = Coy.colors.warning) }
                Text(
                    text(if (state == Inside.State.Unreadable) R.string.photo_unreadable else R.string.photo_too_large),
                    color = Coy.colors.warning,
                    style = Type.meta.breaking,
                )
            }
        }
    }
}

/** Behind that a row to be pushed through helps nobody. */
private const val SHOWN = 12

@Composable
private fun Picture(piece: Piece, name: String, onDrop: () -> Unit) {
    val colors = Coy.colors
    val state = piece.inside?.state
    val says =
        when (state) {
            Inside.State.Preparing -> text(R.string.preparing)
            Inside.State.Unreadable -> text(R.string.photo_unreadable)
            Inside.State.TooLarge -> text(R.string.photo_too_large)
            Inside.State.Ready, null -> null
        }
    Box(Modifier.size(SIDE + OUT)) {
        Shot(
            piece.inside?.takeIf { state == Inside.State.Ready }?.let { ShotAt.Here(it.path) },
            SIDE,
            RoundedCornerShape(14.dp),
            Modifier.align(Alignment.BottomStart).semantics {
                contentDescription = name
                if (says != null) stateDescription = says
            },
        ) {
            if (state == Inside.State.Preparing) {
                WorkingMark(size = 18.dp, color = colors.muted)
            } else if (state != Inside.State.Ready) {
                Glyph(Icons.Alert, size = 22.dp, tint = colors.warning)
            }
        }
        val source = remember { MutableInteractionSource() }
        val out = "${text(R.string.take_out)}, $name"
        // The cross is small, so that the picture is seen, and the finger has as much room as anywhere.
        Box(
            Modifier
                .align(Alignment.TopEnd)
                .size(TouchSize)
                .clickable(source, indication = null, role = Role.Button, onClick = onDrop)
                .semantics { contentDescription = out },
            Alignment.TopEnd,
        ) {
            Box(
                Modifier.size(24.dp).background(colors.composer, CircleShape).padding(2.dp).clip(CircleShape).background(colors.layer3).indication(
                    source,
                    ripple(color = colors.text),
                ),
                Alignment.Center,
            ) { Glyph(Icons.Close, size = 14.dp, tint = colors.text) }
        }
    }
}

@Composable
private fun PieceChip(shown: ShownPiece, files: FieldFiles, high: Dp) {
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
    val what = @Composable {
        Row(Modifier.heightIn(min = high).padding(start = 12.dp, top = 6.dp, bottom = 6.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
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
    Row(
        Modifier.padding(top = OUT).clip(shape).background(colors.plate).border(1.dp, colors.borderMuted, shape),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (files.show == null) what() else Pressable(files.show, says = text(R.string.files_title)) { what() }
        IconAct(Icons.Close, "${text(R.string.take_out)}, $name", { files.drop(shown.piece.id) }, tint = colors.muted, iconSize = 18.dp)
    }
}
