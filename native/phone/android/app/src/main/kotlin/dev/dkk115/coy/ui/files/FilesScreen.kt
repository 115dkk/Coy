package dev.dkk115.coy.ui.files

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.FileQuestion
import dev.dkk115.coy.model.FileRef
import dev.dkk115.coy.model.Hitch
import dev.dkk115.coy.model.Parcel
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.Stage
import dev.dkk115.coy.store.Reply
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.BesideLine
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.GroupName
import dev.dkk115.coy.ui.parts.Hairline
import dev.dkk115.coy.ui.parts.IconAct
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Line
import dev.dkk115.coy.ui.parts.LinkLine
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.Notice
import dev.dkk115.coy.ui.parts.Pressable
import dev.dkk115.coy.ui.parts.TopBar
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.calmAbout
import dev.dkk115.coy.ui.parts.calmTaps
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
import dev.dkk115.coy.ui.parts.Column as ReadingColumn

/** The files of one computer. */
@Immutable
data class FilesShown(
    val computer: Computer,
    val questions: List<FileQuestion> = emptyList(),
    /** On their way, the oldest first: that is the order in which they go. */
    val going: List<Parcel> = emptyList(),
    /** What came and went, the newest first. */
    val past: List<Parcel> = emptyList(),
    /** Bytes in a second, for those whose speed is steady. */
    val steady: Map<FileRef, Long> = emptyMap(),
    /** Those that wait for Wi-Fi because the person said so. */
    val awaitsWifi: Set<FileRef> = emptySet(),
    /** The titles of the conversations that files belong to. */
    val titles: Map<SessionRef, String> = emptyMap(),
    /** The app is getting files ready. */
    val preparing: Boolean = false,
    /** The computer has said what there is. */
    val known: Boolean = true,
    /** The phone has nothing that opens the file, or it is gone. */
    val trouble: FilesTrouble? = null,
)

enum class FilesTrouble { NoApp, Gone }

@Immutable
data class FilesActions(
    val back: (() -> Unit)? = {},
    val answer: (FileQuestion, Reply) -> Unit = { _, _ -> },
    val pause: (FileRef) -> Unit = {},
    val resume: (FileRef) -> Unit = {},
    val cancel: (FileRef) -> Unit = {},
    /** Over mobile data after all. */
    val goNow: (FileRef) -> Unit = {},
    val open: (Parcel) -> Unit = {},
    val share: (Parcel) -> Unit = {},
    val folder: (Parcel) -> Unit = {},
    val talk: (SessionRef) -> Unit = {},
    val hide: (FileRef) -> Unit = {},
    val troubleRead: () -> Unit = {},
)

/** What passes between the phone and a computer, and what has. [chosen]: the file whose choices are open. */
@Composable
fun FilesScreen(shown: FilesShown, actions: FilesActions, modifier: Modifier = Modifier, chosen: FileRef? = null) {
    val colors = Coy.colors
    var opened by remember { mutableStateOf(chosen) }
    val list = rememberLazyListState()
    Column(modifier.fillMaxSize().background(colors.sheet).windowInsetsPadding(WindowInsets.safeDrawing), horizontalAlignment = Alignment.CenterHorizontally) {
        TopBar(
            text(R.string.files_title),
            text(R.string.back),
            actions.back,
            under = {
                if (shown.computer.there) {
                    Text(shown.computer.name, color = colors.muted, style = Type.meta, maxLines = 1, overflow = TextOverflow.Ellipsis)
                } else {
                    LinkLine(shown.computer, lines = 2)
                }
            },
        )
        Hairline()
        val nothing = shown.questions.isEmpty() && shown.going.isEmpty() && shown.past.isEmpty() && !shown.preparing && shown.trouble == null
        if (nothing) {
            Nothing(shown)
            return@Column
        }
        LazyColumn(Modifier.fillMaxSize(), list, PaddingValues(top = 4.dp, bottom = 24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            val wide = Modifier.widthIn(max = ReadingColumn).fillMaxWidth()
            if (shown.trouble != null) {
                item("trouble") {
                    val (what, how) =
                        when (shown.trouble) {
                            FilesTrouble.NoApp -> R.string.file_no_app to R.string.file_no_app_why
                            FilesTrouble.Gone -> R.string.file_gone to R.string.file_gone_why
                        }
                    Notice(text(what), text(how), wide.padding(horizontal = 12.dp).padding(top = 8.dp), text(R.string.ok), actions.troubleRead)
                }
            }
            items(shown.questions, key = { "ask/${it.comes}" }) { question ->
                val from = question.files.singleOrNull()?.agent?.let(shown.titles::get)
                FileQuestionCard(
                    question,
                    from,
                    shown.computer.name,
                    { actions.answer(question, it) },
                    wide.padding(horizontal = 12.dp).padding(top = 8.dp).calmTaps(list),
                )
            }
            if (shown.going.isNotEmpty() || shown.preparing) {
                item("going") { GroupName(text(R.string.files_on_way), wide, shown.going.size) }
                if (shown.preparing) {
                    item("preparing") {
                        Row(wide.padding(horizontal = Edge, vertical = 10.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                            WorkingMark(color = colors.muted)
                            Text(text(R.string.files_preparing), color = colors.muted, style = Type.body)
                        }
                    }
                }
                items(
                    shown.going,
                    key = { it.ref.id },
                    contentType = { "going" },
                ) { file -> Going(file, shown, actions, { opened = file.ref }, wide.calmTaps(list)) }
            }
            if (shown.past.isNotEmpty()) {
                item("past") { GroupName(text(R.string.files_past), wide) }
                items(shown.past, key = { it.ref.id }, contentType = { "past" }) { file -> Past(file, actions, { opened = file.ref }, wide.calmTaps(list)) }
            }
        }
    }
    val file = opened?.let { ref -> (shown.going + shown.past).find { it.ref == ref } }
    if (file != null) FileSheet(file, shown, actions) { opened = null }
}

@Composable
private fun Nothing(shown: FilesShown) {
    Column(Modifier.fillMaxSize().padding(horizontal = 32.dp), Arrangement.spacedBy(6.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
        if (!shown.known) return@Column
        Text(text(R.string.files_none), style = Type.title, textAlign = TextAlign.Center)
        Text(text(R.string.files_none_how), color = Coy.colors.muted, style = Type.body.breaking, textAlign = TextAlign.Center)
    }
}

/** The mark of a file says which way it goes. */
@Composable
private fun Entry(file: Parcel, onClick: () -> Unit, modifier: Modifier, buttons: @Composable () -> Unit, under: @Composable () -> Unit) {
    val colors = Coy.colors
    Pressable(onClick, modifier.padding(horizontal = 8.dp), RoundedCornerShape(12.dp)) {
        Row(Modifier.fillMaxWidth().heightIn(min = 64.dp).padding(start = 12.dp, top = 10.dp, bottom = 10.dp), Arrangement.spacedBy(10.dp)) {
            BesideLine(Type.entry) {
                Glyph(
                    if (file.comes) Icons.Download else Icons.Upload,
                    tint =
                        if (file.stage ==
                            Stage.Failed
                        ) {
                            colors.warning
                        } else {
                            colors.muted
                        },
                )
            }
            Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                Text(withoutDisguise(file.name), style = Type.entry, maxLines = if (largeText) 3 else 2, overflow = TextOverflow.MiddleEllipsis)
                under()
            }
            // In the middle of the two lines that most have. One with more to say has them at its top all the same. They move to the left
            // together: one that was moved alone would lie over the edge of the other.
            Row(Modifier.offset(x = (-4).dp, y = (-2).dp)) { buttons() }
        }
    }
}

@Composable
private fun Going(file: Parcel, shown: FilesShown, actions: FilesActions, onMore: () -> Unit, modifier: Modifier) {
    val colors = Coy.colors
    val resources = LocalResources.current
    val waits = file.ref in shown.awaitsWifi
    val moves = file.stage == Stage.Moving && !waits
    val speed = shown.steady[file.ref]?.takeIf { moves }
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
        val state = if (moves) speed?.let(resources::speed) else resources.stageWords(file.stage, file.comes, shown.computer.there, waits)
        Text(listOfNotNull(amount, state).joinToString(CoreText.AND), color = colors.muted, style = Type.meta.breaking)
        if (moves || file.held > 0) Bar(part(file.held, file.size), Modifier.padding(top = 6.dp, bottom = 2.dp), if (moves) colors.accent else colors.muted)
    }
}

/** Whether trying once more is worth a button: neither a conversation that is gone comes back by that, nor a share that is over. */
private val Parcel.mayTryAgain
    get() = stage == Stage.Failed && why?.mayGoOn != false && why != Hitch.NoSession && (comes || why != Hitch.Unreadable)

@Composable
private fun Past(file: Parcel, actions: FilesActions, onMore: () -> Unit, modifier: Modifier) {
    val colors = Coy.colors
    val resources = LocalResources.current
    val now = rememberNow(everyMs = 30_000)
    val opens = file.comes && file.stage == Stage.Done && file.place != null
    Entry(
        file,
        if (opens) ({ actions.open(file) }) else onMore,
        modifier,
        buttons = {
            IconAct(
                Icons.More,
                "${text(R.string.file_choices)}, ${withoutDisguise(file.name)}",
                onMore,
                tint = colors.muted,
            )
        },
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
    }
}

/** Everything that can be done with a file. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun FileSheet(file: Parcel, shown: FilesShown, actions: FilesActions, onClose: () -> Unit) {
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
        val choices = Triple(file.stage, file.ref in shown.awaitsWifi, file.mayTryAgain)
        Column(Modifier.fillMaxWidth().calmAbout(choices).verticalScroll(rememberScrollState()).padding(vertical = 14.dp)) {
            Text(withoutDisguise(file.name), Modifier.padding(horizontal = Edge).semantics { heading() }, style = Type.title)
            val about = listOfNotNull(file.size?.let(resources::bytes), (file.agent ?: file.session)?.let(shown.titles::get), file.note)
            if (about.isNotEmpty()) {
                Text(about.joinToString(CoreText.AND), Modifier.padding(horizontal = Edge).padding(top = 2.dp), color = colors.muted, style = Type.body)
            }
            Box(Modifier.padding(top = 10.dp))
            val line =
                @Composable { icon: androidx.compose.ui.graphics.vector.ImageVector, name: Int, danger: Boolean, act: () -> Unit ->
                    Line(text(name), Modifier.padding(horizontal = 6.dp), icon = icon, tint = if (danger) colors.danger else colors.text, leads = false) {
                        onClose()
                        act()
                    }
                }
            val landed = file.comes && file.stage == Stage.Done && file.place != null
            if (landed) {
                line(
                    if (isApp(file.name)) Icons.Download else Icons.File,
                    if (isApp(file.name)) R.string.file_install else R.string.file_open,
                    false,
                ) { actions.open(file) }
                line(Icons.Share, R.string.file_share, false) { actions.share(file) }
                line(Icons.Folder, R.string.file_folder, false) { actions.folder(file) }
            }
            if (file.isGoing) {
                if (file.ref in
                    shown.awaitsWifi
                ) {
                    line(Icons.Up, if (file.comes) R.string.file_take_now else R.string.file_send_now, false) { actions.goNow(file.ref) }
                }
                if (file.stage == Stage.Paused) {
                    line(Icons.Play, R.string.files_resume, false) { actions.resume(file.ref) }
                } else {
                    line(Icons.Pause, R.string.files_pause, false) { actions.pause(file.ref) }
                }
            }
            if (file.mayTryAgain) line(Icons.Play, R.string.try_again, false) { actions.resume(file.ref) }
            (file.agent ?: file.session)?.takeIf { it in shown.titles }?.let { session ->
                line(Icons.Talk, R.string.open_session, false) { actions.talk(session) }
            }
            if (file.isGoing) {
                line(Icons.Close, if (file.comes) R.string.file_cancel_coming else R.string.file_cancel_going, true) { actions.cancel(file.ref) }
            } else if (file.isOver) {
                line(Icons.Close, R.string.file_hide, false) { actions.hide(file.ref) }
            }
        }
    }
}
