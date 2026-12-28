package dev.dkk115.coy.ui.side

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.markdown.plainWords
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.RequestRef
import dev.dkk115.coy.model.SideCell
import dev.dkk115.coy.model.SideChat
import dev.dkk115.coy.model.SideState
import dev.dkk115.coy.model.SideTrouble
import dev.dkk115.coy.model.SideWhy
import dev.dkk115.coy.ui.conversation.FOOT
import dev.dkk115.coy.ui.conversation.Following
import dev.dkk115.coy.ui.conversation.Keys
import dev.dkk115.coy.ui.conversation.PlainComposer
import dev.dkk115.coy.ui.conversation.ProgressSheet
import dev.dkk115.coy.ui.conversation.ToEnd
import dev.dkk115.coy.ui.conversation.rememberFollowing
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.BesideLine
import dev.dkk115.coy.ui.parts.Confirming
import dev.dkk115.coy.ui.parts.Further
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Hairline
import dev.dkk115.coy.ui.parts.IconAct
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.ModelActions
import dev.dkk115.coy.ui.parts.ModelField
import dev.dkk115.coy.ui.parts.ModelSheet
import dev.dkk115.coy.ui.parts.OffersAct
import dev.dkk115.coy.ui.parts.TopBar
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.largeText
import dev.dkk115.coy.ui.parts.roomOverKeyboard
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.SideAsked
import dev.dkk115.coy.words.sideSaid
import dev.dkk115.coy.words.text
import kotlinx.coroutines.delay

/** The chat beside a conversation, with what stands around it. */
@Immutable
data class SideShown(
    /** What the conversation is called. */
    val title: String,
    val computer: Computer?,
    val chat: SideChat = SideChat(),
    val cells: List<SideCell> = emptyList(),
    val task: TaskNow = TaskNow(),
    /** Who answers, and who else could. */
    val model: ModelField = ModelField(),
    /** Stopping or clearing did not work. */
    val refused: SideTrouble? = null,
    /** The conversation is not there any more. */
    val gone: Boolean = false,
) {
    val there: Boolean get() = computer?.there == true

    /** False once the computer has said that it knows no side chats. */
    val supported: Boolean get() = chat.supported && computer?.sideChat != false

    /** Nobody can answer, as far as is known. */
    val hasNobody: Boolean get() = chat.isRead && chat.answers == null

    val mayAsk: Boolean get() = there && supported && !gone && !hasNobody && !chat.isAnswering
}

@Immutable
data class SideActions(
    val back: () -> Unit = {},
    /** Sends what is in the field. */
    val send: () -> Unit = {},
    /** Asks this once more, and leaves alone what is typed. */
    val ask: (String) -> Unit = {},
    val stop: () -> Unit = {},
    /** Puts an answer into the field for the message to the agent, and goes there. */
    val put: (String) -> Unit = {},
    val clear: () -> Unit = {},
    val model: ModelActions = ModelActions(),
    /** To what waits for the person in the task. */
    val request: (RequestRef) -> Unit = {},
    /** Reads the chat once more. */
    val again: () -> Unit = {},
    /** What was refused is read. */
    val read: () -> Unit = {},
)

/** What lies over the page. */
private enum class Over { Model, Clearing, Steps }

@Composable
fun SideScreen(
    shown: SideShown,
    field: TextFieldState,
    actions: SideActions,
    modifier: Modifier = Modifier,
    following: Following = rememberFollowing(null),
    keys: Keys = remember { Keys() },
) {
    val colors = Coy.colors
    val chat = shown.chat
    var over by rememberSaveable { mutableStateOf<Over?>(null) }
    val close = { over = null }
    val ask = { question: String ->
        following.follows = true
        actions.ask(question)
    }
    BeginsToWrite(shown, keys)
    Column(
        modifier
            .fillMaxSize()
            .background(colors.sheet)
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)),
    ) {
        // Over the keyboard a large text has room for what is said and for the field.
        val room = roomOverKeyboard(if (largeText) 460.dp else 300.dp)
        if (room) Top(shown, actions.back, { over = Over.Model }, { over = Over.Clearing })
        // A request is told also where there is room for little else.
        if (room || shown.task.asks.isNotEmpty()) {
            TaskLine(shown.task, shown.computer, actions.request, { over = Over.Steps }, Modifier.padding(bottom = 4.dp))
            Hairline()
        }
        Box(Modifier.weight(1f).fillMaxWidth()) {
            if (shown.cells.isEmpty()) {
                Instead(shown, actions.again)
            } else {
                Exchanges(shown, following, actions.copy(ask = ask))
                ToEnd(following, Modifier.align(Alignment.BottomCenter))
            }
        }
        Announces(chat)
        Foot(shown, field, keys, over != null, room, actions, { over = Over.Model }) {
            following.follows = true
            actions.send()
        }
    }
    when (over) {
        Over.Model -> {
            ModelSheet(shown.model, actions.model, close)
        }

        Over.Clearing -> {
            Confirming(text(R.string.side_clear_ask), text(R.string.side_clear_what), text(R.string.side_clear), {
                actions.clear()
                close()
            }, close)
        }

        Over.Steps -> {
            val progress = shown.task.progress
            if (progress != null) ProgressSheet(progress, shown.there, close) else LaunchedEffect(Unit) { close() }
        }

        null -> {}
    }
}

/** Whoever opens it for the first time wants to ask something. Whoever finds answers there may want to read them. */
@Composable
private fun BeginsToWrite(shown: SideShown, keys: Keys) {
    var looked by rememberSaveable { mutableStateOf(false) }
    val known = shown.chat.isRead || shown.cells.isNotEmpty()
    LaunchedEffect(known) {
        if (!known || looked) return@LaunchedEffect
        looked = true
        if (shown.cells.isEmpty() && shown.mayAsk) keys.want()
    }
}

@Composable
private fun Top(shown: SideShown, onBack: () -> Unit, onModel: () -> Unit, onClear: () -> Unit) {
    val can = shown.there && shown.supported && !shown.gone
    TopBar(
        text(R.string.side_chat),
        text(R.string.back),
        onBack,
        under = { Text(shown.title, color = Coy.colors.muted, style = Type.meta, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        end = {
            OffersAct(
                listOfNotNull(
                    Further(text(R.string.side_choose_model), Icons.Model, onModel).takeIf { can && shown.chat.isRead },
                    Further(text(R.string.side_clear), Icons.Clear, onClear).takeIf { can && shown.chat.exchanges.isNotEmpty() },
                ),
            )
        },
    )
}

/** What stands there before the first question, or when there is nothing to show. */
@Composable
private fun Instead(shown: SideShown, onAgain: () -> Unit) {
    val chat = shown.chat
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 32.dp, vertical = 12.dp),
        Arrangement.spacedBy(6.dp, Alignment.CenterVertically),
        Alignment.CenterHorizontally,
    ) {
        val quiet = @Composable { words: String -> Text(words, color = Coy.colors.muted, style = Type.body.breaking, textAlign = TextAlign.Center) }
        when {
            shown.gone -> {
                quiet(text(R.string.conversation_gone))
            }

            !shown.supported -> {
                quiet(text(R.string.side_chat_old))
            }

            chat.trouble != null && shown.there -> {
                val said = LocalResources.current.sideSaid(chat.trouble, SideAsked.Reading)
                quiet(said.what)
                said.detail?.let { Text(it, color = Coy.colors.muted, style = Type.meta.breaking, textAlign = TextAlign.Center) }
                if (chat.trouble.why.passes) Act(text(R.string.try_again), onAgain, Modifier.padding(top = 8.dp))
            }

            chat.answers != null -> {
                Text(text(R.string.side_empty), style = Type.title, textAlign = TextAlign.Center)
                quiet(text(R.string.side_who, chat.answers.name))
            }

            // That nobody can answer stands over the field, and that the computer is away at the top.
            !chat.isRead && shown.there -> {
                Loading()
            }
        }
    }
}

/** It may be another one the next time. */
private val SideWhy.passes: Boolean get() = this != SideWhy.NoConversation && this != SideWhy.OtherVersion

/** What comes sooner needs no word. */
private const val SOON_MS = 400L

@Composable
private fun Loading() {
    var late by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        delay(SOON_MS)
        late = true
    }
    if (!late) return
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        WorkingMark(color = Coy.colors.muted)
        Text(text(R.string.loading), color = Coy.colors.muted, style = Type.body)
    }
}

/** What never scrolls away: what is wrong, how much the next question sends, and the field. [room]: there is some over the keyboard. */
@Composable
private fun Foot(
    shown: SideShown,
    field: TextFieldState,
    keys: Keys,
    covered: Boolean,
    room: Boolean,
    actions: SideActions,
    onModel: () -> Unit,
    onSend: () -> Unit,
) {
    val chat = shown.chat
    val typed by remember(field) { derivedStateOf { field.text.isNotBlank() } }
    val open = shown.supported && !shown.gone
    Column(
        Modifier
            .fillMaxWidth()
            .background(Coy.colors.sheet)
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom))
            .padding(horizontal = 12.dp)
            .padding(top = 4.dp, bottom = 10.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Column(Modifier.weight(1f, fill = false).widthIn(max = FOOT).fillMaxWidth()) {
            Trouble(shown, typed, actions, onModel)
            val next = chat.tokens?.let { text(if (chat.cached) R.string.side_next_cached else R.string.side_next, it) }
            // Whoever has just written a question sees there why it cannot go. The field stays where it is whatever stands over it.
            val small = if (shown.there) next.takeIf { open && room } else text(R.string.not_connected)
            if (small != null) Text(small, Modifier.padding(horizontal = 18.dp).padding(bottom = 4.dp), color = Coy.colors.muted, style = Type.meta.breaking)
        }
        // Where nothing can be asked any more, only what was written is left to be taken along.
        if (!open && !typed) return@Column
        PlainComposer(
            field,
            text(R.string.side_hint),
            shown.mayAsk,
            onSend,
            Modifier.widthIn(max = FOOT),
            onStop = actions.stop.takeIf { chat.isAnswering && shown.there },
            keys = keys,
            covered = covered,
        )
    }
}

/** What has gone wrong, or keeps anybody from answering. [typed]: a question that came back is in the field still. */
@Composable
private fun Trouble(shown: SideShown, typed: Boolean, actions: SideActions, onModel: () -> Unit) {
    val chat = shown.chat
    val refused = chat.refused?.trouble?.takeIf { typed && !chat.isAnswering }
    val unread = chat.trouble?.takeIf { shown.cells.isNotEmpty() && shown.there }
    when {
        shown.gone || !shown.supported -> {
            // Where nothing else is to be read it stands in the middle of the page.
            if (shown.gone && shown.cells.isNotEmpty()) Told(SideTrouble(SideWhy.NoConversation), SideAsked.Reading)
        }

        shown.refused != null -> {
            Told(shown.refused, SideAsked.Change) { IconAct(Icons.Close, text(R.string.close), actions.read, tint = Coy.colors.muted, iconSize = 18.dp) }
        }

        shown.hasNobody -> {
            Told(SideTrouble(SideWhy.NoModel), SideAsked.Question, below = { if (shown.there) Act(text(R.string.side_choose_model), onModel) })
        }

        refused != null -> {
            Told(refused, SideAsked.Question)
        }

        unread != null -> {
            Told(unread, SideAsked.Reading, below = { if (unread.why.passes) Act(text(R.string.try_again), actions.again) })
        }
    }
}

@Composable
private fun Told(trouble: SideTrouble, asked: SideAsked, below: (@Composable () -> Unit)? = null, end: (@Composable () -> Unit)? = null) {
    val said = LocalResources.current.sideSaid(trouble, asked)
    val colors = Coy.colors
    Row(
        Modifier.fillMaxWidth().padding(start = 10.dp, bottom = 6.dp).semantics { liveRegion = LiveRegionMode.Polite },
        Arrangement.spacedBy(8.dp),
    ) {
        BesideLine(Type.body) { Glyph(Icons.Alert, size = 17.dp, tint = colors.warning) }
        Column(Modifier.weight(1f)) {
            // A long one is scrolled, and what can be done about it stays in reach.
            val highest = LocalWindowInfo.current.containerDpSize.height * 0.36f
            Column(Modifier.weight(1f, fill = false).heightIn(max = highest).verticalScroll(rememberScrollState()), Arrangement.spacedBy(2.dp)) {
                Text(said.what, style = Type.body.breaking)
                if (said.detail != null) Text(said.detail, color = colors.muted, style = Type.meta.breaking)
            }
            if (below != null) Box(Modifier.padding(top = 6.dp)) { below() }
        }
        end?.invoke()
    }
}

/** So long the words stand there for a screen reader to take. */
private const val HEARD_MS = 2_000L

/** Has a screen reader say once what came of a question that was waited for here. While the answer grows nothing is said. */
@Composable
private fun Announces(chat: SideChat) {
    val resources = LocalResources.current
    var before by remember { mutableStateOf<Set<String>?>(null) }
    var said by remember { mutableStateOf("") }
    LaunchedEffect(chat.isAnswering) {
        if (chat.isAnswering) {
            before = chat.exchanges.filter { it.state != SideState.Running }.mapTo(HashSet()) { it.id }
            said = ""
            return@LaunchedEffect
        }
        val last = chat.exchanges.lastOrNull()?.takeIf { it.id !in (before ?: return@LaunchedEffect) } ?: return@LaunchedEffect
        before = null
        said =
            when {
                last.state == SideState.Done -> resources.text(R.string.side_answer, plainWords(last.answer))
                last.trouble != null -> resources.sideSaid(last.trouble, SideAsked.Answer).what
                else -> return@LaunchedEffect
            }
        delay(HEARD_MS)
        said = ""
    }
    val now = said
    Box(
        Modifier.size(1.dp).semantics {
            liveRegion = LiveRegionMode.Polite
            if (now.isNotEmpty()) contentDescription = now
        },
    )
}
