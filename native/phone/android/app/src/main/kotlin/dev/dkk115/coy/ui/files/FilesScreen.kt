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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.FileQuestion
import dev.dkk115.coy.model.FileRef
import dev.dkk115.coy.model.Parcel
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.store.Reply
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.GroupName
import dev.dkk115.coy.ui.parts.Hairline
import dev.dkk115.coy.ui.parts.LinkLine
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.Notice
import dev.dkk115.coy.ui.parts.TopBar
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.calmTaps
import dev.dkk115.coy.ui.parts.largeText
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.speed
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
    /** Gives up everything that the app is still getting ready. */
    val giveUpReadying: () -> Unit = {},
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
                    TroubleOfFile(shown.trouble, actions.troubleRead, wide.padding(horizontal = 12.dp).padding(top = 8.dp))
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
                        val cancel = @Composable { Act(text(R.string.cancel), actions.giveUpReadying, Modifier.calmTaps(list), Look.Bare) }
                        Column(wide) {
                            // The button's word ends where the others do.
                            Row(Modifier.padding(start = Edge, end = 4.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                                WorkingMark(color = colors.muted)
                                Text(text(R.string.files_preparing), Modifier.weight(1f), color = colors.muted, style = Type.body.breaking)
                                if (!largeText) cancel()
                            }
                            if (largeText) Box(Modifier.padding(start = 4.dp)) { cancel() }
                        }
                    }
                }
                items(
                    shown.going,
                    key = { it.ref.id },
                    contentType = { "going" },
                ) { file ->
                    val waits = file.ref in shown.awaitsWifi
                    GoingLine(file, waits, shown.computer.there, shown.steady[file.ref], actions, { opened = file.ref }, wide.calmTaps(list))
                }
            }
            if (shown.past.isNotEmpty()) {
                item("past") { GroupName(text(R.string.files_past), wide) }
                items(shown.past, key = { it.ref.id }, contentType = { "past" }) { file ->
                    PastLine(file, actions, { opened = file.ref }, wide.calmTaps(list))
                }
            }
        }
    }
    val file = opened?.let { ref -> (shown.going + shown.past).find { it.ref == ref } }
    if (file != null) {
        val session = file.agent ?: file.session
        FileSheet(
            file,
            waits = file.ref in shown.awaitsWifi,
            from = session?.let(shown.titles::get),
            actions,
            onClose = { opened = null },
            onTalk = session?.takeIf { it in shown.titles }?.let { { actions.talk(it) } },
            onHide = { actions.hide(file.ref) },
        )
    }
}

/** Why a file was not opened, until the person has read it. */
@Composable
internal fun TroubleOfFile(trouble: FilesTrouble, onRead: () -> Unit, modifier: Modifier = Modifier) {
    val (what, how) =
        when (trouble) {
            FilesTrouble.NoApp -> R.string.file_no_app to R.string.file_no_app_why
            FilesTrouble.Gone -> R.string.file_gone to R.string.file_gone_why
        }
    Notice(text(what), text(how), modifier, text(R.string.ok), onRead)
}

@Composable
private fun Nothing(shown: FilesShown) {
    Column(Modifier.fillMaxSize().padding(horizontal = 32.dp), Arrangement.spacedBy(6.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
        if (!shown.known) return@Column
        Text(text(R.string.files_none), style = Type.title, textAlign = TextAlign.Center)
        Text(text(R.string.files_none_how), color = Coy.colors.muted, style = Type.body.breaking, textAlign = TextAlign.Center)
    }
}
