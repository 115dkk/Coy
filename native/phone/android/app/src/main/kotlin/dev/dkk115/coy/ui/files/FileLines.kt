package dev.dkk115.coy.ui.files

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Hitch
import dev.dkk115.coy.model.Parcel
import dev.dkk115.coy.model.Stage
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.BesideLine
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.IconAct
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Line
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.Pressable
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.calmAbout
import dev.dkk115.coy.ui.parts.largeText
import dev.dkk115.coy.ui.parts.rememberNow
import dev.dkk115.coy.ui.parts.withoutDisguise
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.CoreText
import dev.dkk115.coy.words.ago
import dev.dkk115.coy.words.amount
import dev.dkk115.coy.words.bytes
import dev.dkk115.coy.words.hitchWords
import dev.dkk115.coy.words.speed
import dev.dkk115.coy.words.stageWords
import dev.dkk115.coy.words.text

// The files as lines, wherever they are shown: on their own page, and in a conversation whose agent has sent them.

/** The mark of a file says which way it goes. */
@Composable
private fun Entry(file: Parcel, onClick: (() -> Unit)?, modifier: Modifier, buttons: @Composable () -> Unit, under: @Composable ColumnScope.() -> Unit) =
    FileEntry(
        file.name,
        if (file.comes) Icons.Download else Icons.Upload,
        if (file.stage == Stage.Failed) Coy.colors.warning else Coy.colors.muted,
        onClick,
        modifier,
        buttons,
        under,
    )

/** An entry of a list of files: a mark, the name, and what there is to say of it [under] that. */
@Composable
internal fun FileEntry(
    name: String,
    icon: ImageVector,
    tint: Color,
    onClick: (() -> Unit)?,
    modifier: Modifier = Modifier,
    buttons: @Composable () -> Unit = {},
    under: @Composable ColumnScope.() -> Unit,
) {
    val row = @Composable {
        Row(Modifier.fillMaxWidth().heightIn(min = 64.dp).padding(start = 12.dp, top = 10.dp, bottom = 10.dp), Arrangement.spacedBy(10.dp)) {
            BesideLine(Type.entry) { Glyph(icon, tint = tint) }
            Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                Text(withoutDisguise(name), style = Type.entry, maxLines = if (largeText) 3 else 2, overflow = TextOverflow.MiddleEllipsis)
                under()
            }
            // In the middle of the two lines that most have. One with more to say has them at its top all the same. They move to the left
            // together: one that was moved alone would lie over the edge of the other.
            Row(Modifier.offset(x = (-4).dp, y = (-2).dp)) { buttons() }
        }
    }
    val place = modifier.padding(horizontal = 8.dp)
    if (onClick == null) Box(place) { row() } else Pressable(onClick, place, RoundedCornerShape(12.dp)) { row() }
}

/** One that is on its way. [waits]: for Wi-Fi, because the person said so. [there]: its computer is. [perSecond]: how fast it is, while that is steady. */
@Composable
internal fun GoingLine(
    file: Parcel,
    waits: Boolean,
    there: Boolean,
    perSecond: Long?,
    actions: FilesActions,
    onMore: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = Coy.colors
    val resources = LocalResources.current
    val moves = file.stage == Stage.Moving && !waits
    val name = withoutDisguise(file.name)
    Entry(
        file,
        onMore,
        modifier,
        buttons = {
            if (largeText) {
                // The name needs the room, and the choices have this too.
            } else if (file.stage == Stage.Paused) {
                IconAct(Icons.Play, "${text(R.string.files_resume)}, $name", { actions.resume(file.ref) })
            } else {
                IconAct(Icons.Pause, "${text(R.string.files_pause)}, $name", { actions.pause(file.ref) })
            }
            IconAct(Icons.More, "${text(R.string.file_choices)}, $name", onMore, tint = colors.muted)
        },
    ) {
        val amount = resources.amount(file.held, file.size).takeIf { moves || file.held > 0 } ?: file.size?.let(resources::bytes)
        val state = if (moves) perSecond?.let(resources::speed) else resources.stageWords(file.stage, file.comes, there, waits)
        Text(listOfNotNull(amount, state).joinToString(CoreText.AND), color = colors.muted, style = Type.meta.breaking)
        if (moves || file.held > 0) Bar(part(file.held, file.size), Modifier.padding(top = 6.dp, bottom = 2.dp), if (moves) colors.accent else colors.muted)
    }
}

/**
 * Whether trying once more is worth a button: neither a conversation that is gone comes back by that, nor a share that is over. With a computer
 * that is too old nobody can, and what was sent to it goes by itself once that is updated.
 */
internal val Parcel.mayTryAgain
    get() = stage == Stage.Failed && why?.mayGoOn != false && why != Hitch.NoSession && why != Hitch.TooOld && (comes || why != Hitch.Unreadable)

/** It lies on this phone, and can be opened. */
internal val Parcel.hasLanded get() = comes && stage == Stage.Done && place != null

/** One that came or went, or did not. [onMore]: null when there is nothing more to choose. [button]: with one that opens it. */
@Composable
internal fun PastLine(file: Parcel, actions: FilesActions, onMore: (() -> Unit)?, modifier: Modifier = Modifier, button: Boolean = false) {
    val colors = Coy.colors
    val resources = LocalResources.current
    val now = rememberNow(everyMs = 30_000)
    val opens = file.hasLanded
    val choices = "${text(R.string.file_choices)}, ${withoutDisguise(file.name)}"
    Entry(
        file,
        if (opens) ({ actions.open(file) }) else onMore,
        modifier,
        buttons = { if (onMore != null) IconAct(Icons.More, choices, onMore, tint = colors.muted) },
    ) {
        val came =
            when (file.stage) {
                Stage.Done -> if (file.comes) R.string.file_came else R.string.file_went
                Stage.Refused -> R.string.file_refused
                Stage.Cancelled -> R.string.turn_cancelled
                else -> if (file.comes) R.string.note_file_lost_coming else R.string.note_file_lost_going
            }
        val lost = file.stage == Stage.Failed
        val size = file.size?.takeIf { file.stage == Stage.Done }?.let(resources::bytes)
        val at = remember(file.changedAt, now, resources) { resources.ago(file.changedAt, now) }
        Text(listOfNotNull(text(came), size, at).joinToString(CoreText.AND), color = if (lost) colors.warning else colors.muted, style = Type.meta)
        if (lost) {
            Text(resources.hitchWords(file.why, file.comes), color = colors.muted, style = Type.body.breaking)
            if (file.mayTryAgain) Act(text(R.string.try_again), { actions.resume(file.ref) }, Modifier.padding(top = 6.dp), Look.Plain)
        }
        if (opens && button) {
            Act(text(if (isApp(file.name)) R.string.file_install else R.string.file_open), { actions.open(file) }, Modifier.padding(top = 6.dp), Look.Tinted)
        }
    }
}

/**
 * Everything that can be done with a file. [waits]: as in [GoingLine]. [from]: the title of the conversation that it belongs to, which [onTalk]
 * opens. [onHide] takes it off the list; null where there is none.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun FileSheet(
    file: Parcel,
    waits: Boolean,
    from: String?,
    actions: FilesActions,
    onClose: () -> Unit,
    onTalk: (() -> Unit)? = null,
    onHide: (() -> Unit)? = null,
) {
    val colors = Coy.colors
    val resources = LocalResources.current
    ModalBottomSheet(
        onDismissRequest = onClose,
        sheetState = rememberBottomSheetState(SheetValue.Hidden, enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded)),
        containerColor = if (colors.dark) colors.band else colors.base,
        scrimColor = colors.scrim,
        dragHandle = null,
    ) {
        // What can be done changes with the file and the network, and "over mobile data" may come to lie where "pause" was.
        val choices = Triple(file.stage, waits, file.mayTryAgain)
        Column(Modifier.fillMaxWidth().calmAbout(choices).verticalScroll(rememberScrollState()).padding(vertical = 14.dp)) {
            Text(withoutDisguise(file.name), Modifier.padding(horizontal = Edge).semantics { heading() }, style = Type.title)
            val about = listOfNotNull(file.size?.let(resources::bytes), from, file.note)
            if (about.isNotEmpty()) {
                Text(about.joinToString(CoreText.AND), Modifier.padding(horizontal = Edge).padding(top = 2.dp), color = colors.muted, style = Type.body)
            }
            Box(Modifier.padding(top = 10.dp))
            val line =
                @Composable { icon: ImageVector, name: Int, danger: Boolean, act: () -> Unit ->
                    Line(text(name), Modifier.padding(horizontal = 6.dp), icon = icon, tint = if (danger) colors.danger else colors.text, leads = false) {
                        onClose()
                        act()
                    }
                }
            if (file.hasLanded) {
                line(
                    if (isApp(file.name)) Icons.Download else Icons.File,
                    if (isApp(file.name)) R.string.file_install else R.string.file_open,
                    false,
                ) { actions.open(file) }
                line(Icons.Share, R.string.file_share, false) { actions.share(file) }
                line(Icons.Folder, R.string.file_folder, false) { actions.folder(file) }
            }
            if (file.isGoing) {
                if (waits) line(Icons.Up, if (file.comes) R.string.file_take_now else R.string.file_send_now, false) { actions.goNow(file.ref) }
                if (file.stage == Stage.Paused) {
                    line(Icons.Play, R.string.files_resume, false) { actions.resume(file.ref) }
                } else {
                    line(Icons.Pause, R.string.files_pause, false) { actions.pause(file.ref) }
                }
            }
            if (file.mayTryAgain) line(Icons.Play, R.string.try_again, false) { actions.resume(file.ref) }
            if (onTalk != null) line(Icons.Talk, R.string.open_conversation, false, onTalk)
            if (file.isGoing) {
                line(Icons.Close, if (file.comes) R.string.file_cancel_coming else R.string.file_cancel_going, true) { actions.cancel(file.ref) }
            } else if (file.isOver && onHide != null) {
                line(Icons.Close, R.string.file_hide, false, onHide)
            }
        }
    }
}
