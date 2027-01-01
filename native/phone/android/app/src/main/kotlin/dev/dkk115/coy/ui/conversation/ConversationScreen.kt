package dev.dkk115.coy.ui.conversation

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.interaction.DragInteraction
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Ask
import dev.dkk115.coy.model.Asks
import dev.dkk115.coy.model.Cell
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.Conversation
import dev.dkk115.coy.model.Decision
import dev.dkk115.coy.model.Doing
import dev.dkk115.coy.model.Older
import dev.dkk115.coy.model.PendingUndo
import dev.dkk115.coy.model.PieceState
import dev.dkk115.coy.model.Reading
import dev.dkk115.coy.model.RequestRef
import dev.dkk115.coy.model.Row
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.Uncleared
import dev.dkk115.coy.model.Waiting
import dev.dkk115.coy.model.WayOn
import dev.dkk115.coy.model.Work
import dev.dkk115.coy.model.folderName
import dev.dkk115.coy.store.Outgoing
import dev.dkk115.coy.store.namedIn
import dev.dkk115.coy.ui.files.FilesActions
import dev.dkk115.coy.ui.files.FilesTrouble
import dev.dkk115.coy.ui.files.TroubleOfFile
import dev.dkk115.coy.ui.hooks.HookAsk
import dev.dkk115.coy.ui.hooks.HookOver
import dev.dkk115.coy.ui.hooks.rememberHookOver
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Asked
import dev.dkk115.coy.ui.parts.BesideLine
import dev.dkk115.coy.ui.parts.Card
import dev.dkk115.coy.ui.parts.Deciding
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Fact
import dev.dkk115.coy.ui.parts.Facts
import dev.dkk115.coy.ui.parts.Further
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Hairline
import dev.dkk115.coy.ui.parts.IconAct
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.InnerShape
import dev.dkk115.coy.ui.parts.LinkLine
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.ModelActions
import dev.dkk115.coy.ui.parts.ModelChip
import dev.dkk115.coy.ui.parts.ModelField
import dev.dkk115.coy.ui.parts.ModelSheet
import dev.dkk115.coy.ui.parts.Notice
import dev.dkk115.coy.ui.parts.OffersAct
import dev.dkk115.coy.ui.parts.Pressable
import dev.dkk115.coy.ui.parts.Renaming
import dev.dkk115.coy.ui.parts.Target
import dev.dkk115.coy.ui.parts.TopBar
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.parts.UltracodeChip
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.about
import dev.dkk115.coy.ui.parts.calmTaps
import dev.dkk115.coy.ui.parts.facts
import dev.dkk115.coy.ui.parts.icon
import dev.dkk115.coy.ui.parts.largeText
import dev.dkk115.coy.ui.parts.name
import dev.dkk115.coy.ui.parts.rememberNow
import dev.dkk115.coy.ui.parts.roomOverKeyboard
import dev.dkk115.coy.ui.side.Unasked
import dev.dkk115.coy.ui.side.UnaskedLine
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.LocalMotion
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.CoreText
import dev.dkk115.coy.words.text
import kotlinx.coroutines.launch
import kotlin.math.roundToInt
import dev.dkk115.coy.ui.parts.Column as ReadingColumn

/** A conversation with all that stands around it. */
@Immutable
data class Talk(
    val title: String,
    val computer: Computer?,
    val folder: String?,
    val several: Boolean,
    val conversation: Conversation?,
    val cells: List<Cell>,
    /** What was sent and is not among the cells yet. */
    val outgoing: List<Outgoing> = emptyList(),
    /** What waits for the person in this session, the oldest first. */
    val asks: List<Ask> = emptyList(),
    /** The pictures and files of the message that is being written. */
    val pieces: List<ShownPiece> = emptyList(),
    /** What has become of the files that messages speak of, by their ids. */
    val states: Map<String, PieceState> = emptyMap(),
    /** What is sent goes over mobile data. */
    val metered: Boolean = false,
    /** The files that agents have sent to this phone, for the cards that are about them. */
    val sent: SentShown = SentShown(),
    /** One of them could not be opened. */
    val trouble: FilesTrouble? = null,
    val usage: UsageAsked = UsageAsked(),
    val ways: WaysAsked = WaysAsked(),
    /** The model that the next message goes to. */
    val model: ModelField = ModelField(),
    val runs: RunsAsked = RunsAsked(),
    /** It is among those on the first screen: what an agent of it says is not, and cannot be put away by itself. */
    val listed: Boolean = false,
    val returns: ReturnAsked = ReturnAsked(),
    val undo: PendingUndo? = null,
    /** The last act on the goal was refused. */
    val goalRefused: Boolean = false,
    /** The computer has side chats, as far as is known. */
    val side: Boolean = false,
    /** Why a question in the field did not go to the side chat. */
    val unasked: Unasked? = null,
    /** The hooks of the folder wait for a yes or a no. */
    val hooks: HookAsk? = null,
    /** How far the repair of a damaged conversation is, or its copy. */
    val mending: Mending? = null,
) {
    /** Nothing goes on in it, or waits: it can be put away. */
    val done: Boolean
        get() {
            val about = conversation?.about ?: return false
            val rests = !about.working && about.waiting.isEmpty() && about.runs.isEmpty() && about.goesOnAt == null
            return listed && rests && computer?.there == true && asks.isEmpty() && outgoing.isEmpty()
        }

    val working: Boolean get() = conversation?.about?.working == true

    /** What goes on. The computer tells of a compaction a moment after the person has asked for it here. */
    val doing: Doing? get() = conversation?.about?.doing ?: usage.compactingSince?.let { Doing(Work.Compacting, it) }

    /** The computer refuses to empty the context while something is under way with it. */
    val clears: Boolean
        get() {
            val stands = rests && !usage.compacting && !usage.clearing && conversation?.about?.waiting.orEmpty().isEmpty()
            return stands && outgoing.all { it.state == Outgoing.State.Refused }
        }

    /** The computer is there and no turn is at work: what was said can be changed. */
    val rests: Boolean get() = computer?.there == true && conversation?.about?.working == false
}

@Immutable
data class TalkActions(
    /** Null when the list of sessions stands beside. */
    val back: (() -> Unit)? = {},
    val send: () -> Unit = {},
    val stop: () -> Unit = {},
    val decide: (RequestRef, Decision) -> Unit = { _, _ -> },
    val request: (RequestRef) -> Unit = {},
    val open: (SessionRef) -> Unit = {},
    val again: (String) -> Unit = {},
    val takeBack: (String) -> Unit = {},
    val openAgain: () -> Unit = {},
    /** Reads the messages before the first one that is here. */
    val readOlder: () -> Unit = {},
    /** How pictures and files come to the message. */
    val add: Adding = Adding(),
    /** What the message can name. */
    val names: Names = Names(),
    val dropPiece: (String) -> Unit = {},
    /** The page of the files. */
    val files: () -> Unit = {},
    /** Sends a message although a file of it is not there. */
    val withoutFiles: (String) -> Unit = {},
    /** What can be done with the files that agents have sent. */
    val sent: FilesActions = FilesActions(),
    val usage: UsageActions = UsageActions(),
    val ways: WaysActions = WaysActions(),
    val model: ModelActions = ModelActions(),
    /** Ends a run of ultracode. */
    val stopRun: (String) -> Unit = {},
    /** Puts the conversation away, under its title, and leaves it. */
    val archive: (String) -> Unit = {},
    /** Shows what a turn changed, by its checkpoint; null: what has changed in the project. */
    val changes: (String?) -> Unit = {},
    val goal: GoalActions = GoalActions(),
    /** Going back to a message, and on from it in a new conversation. */
    val returns: ReturnActions = ReturnActions(),
    val damage: DamageActions = DamageActions(),
    val rename: (String) -> Unit = {},
    /** To the chat beside the conversation. */
    val side: () -> Unit = {},
    /** To the field for a new task. */
    val fresh: () -> Unit = {},
    /** To where tasks are looked for, and what is archived. */
    val find: () -> Unit = {},
    /** To a page of the computer's settings. */
    val page: (String) -> Unit = {},
    /** To the hooks of the computer. */
    val hooks: () -> Unit = {},
)

/**
 * Keeps the end of the conversation in sight for as long as the person is there. Whoever scrolls up reads: from then on nothing moves under
 * their eyes, however much is written below.
 */
@Stable
class Following(val list: LazyListState, follows: Boolean = true) {
    var follows by mutableStateOf(follows)

    /** Goes to the end in the same pass that lays the new text out, so that it does not appear below first and jump then. */
    fun keep() {
        val end = list.layoutInfo.totalItemsCount.coerceAtLeast(ends)
        if (follows && end > 0) list.requestScrollToItem(end - 1)
    }

    /**
     * Keeps what is read where it is when earlier messages come in above it: [places] says where each entry stands from now on. The list does
     * that by itself for an entry that it finds again, which it does only near where it was.
     */
    fun hold(places: Map<Any, Int>) {
        if (follows) return
        val seen = list.layoutInfo.visibleItemsInfo
        val first = seen.firstOrNull() ?: return
        if (places[first.key]?.let { it - first.index in 0..FOUND_AGAIN } == true) return
        val stays = seen.firstOrNull { it.key in places } ?: return
        list.requestScrollToItem(places.getValue(stays.key), -stays.offset)
    }

    /** How many entries the list is about to have. */
    var ends = 0

    companion object {
        private const val FOUND_AGAIN = 60

        val Saver =
            listSaver<Following, Any>(
                save = { listOf(it.list.firstVisibleItemIndex, it.list.firstVisibleItemScrollOffset, it.follows) },
                restore = { Following(LazyListState(it[0] as Int, it[1] as Int), it[2] as Boolean) },
            )
    }
}

@Composable
fun rememberFollowing(key: Any?): Following = rememberSaveable(key, saver = Following.Saver) { Following(LazyListState()) }

@Composable
fun ConversationScreen(
    talk: Talk,
    /** Null while there is nobody to write to. */
    field: TextFieldState?,
    actions: TalkActions,
    modifier: Modifier = Modifier,
    following: Following = rememberFollowing(talk.conversation?.ref),
    keys: Keys = remember { Keys() },
) {
    val colors = Coy.colors
    var step by remember { mutableStateOf<Row?>(null) }
    var uses by remember { mutableStateOf(false) }
    var plans by remember { mutableStateOf(false) }
    var renames by remember { mutableStateOf(false) }
    if (renames) Renaming(talk.title, actions.rename, { renames = false })
    if (talk.returns.message != null) ReturnSheet(talk.returns, actions.returns)
    val there = talk.computer?.there == true
    // The turn that is to go on in a model that the person is looking for.
    var goesOnIn by remember { mutableStateOf<String?>(null) }
    val about = talk.conversation?.about
    var goal by remember { mutableStateOf(false) }
    val aims = about?.goal
    val around = GoalAround(there, rests = talk.rests && about?.runs.orEmpty().isEmpty(), talk.goalRefused)
    if (goal) GoalSheet(aims, around, actions.goal) { goal = false }
    val look = {
        uses = true
        actions.usage.look()
    }
    val compact = {
        // What comes of it is told where the conversation ends.
        following.follows = true
        actions.usage.compact()
    }
    val clear = {
        following.follows = true
        actions.usage.clear()
    }
    var picks by rememberSaveable { mutableStateOf(false) }
    val offered = remember(talk) { Command.entries.filter(talk::takes) }
    val give = { command: Command, words: String ->
        when (command) {
            Command.New -> actions.fresh()
            Command.Model, Command.Effort -> picks = true
            Command.Ultracode -> actions.model.ultracode(talk.model.ultracode != true)
            Command.Goal -> if (words.isEmpty()) goal = true else actions.goal.set(words, null)
            Command.Side -> actions.side()
            Command.Compact -> compact()
            Command.Clear -> clear()
            Command.Context -> look()
            Command.Archived -> actions.find()
            Command.Hooks -> actions.hooks()
            else -> command.page?.let(actions.page)
        }
        Unit
    }
    val giving = rememberGiving(field, offered, give)
    val uncleared =
        when (talk.usage.uncleared) {
            Uncleared.Empty -> text(R.string.clear_empty)
            Uncleared.Failed -> text(R.string.clear_failed)
            null -> null
        }
    LaunchedEffect(uncleared) {
        if (uncleared != null) {
            giving.tell(uncleared)
            actions.usage.unclearedRead()
        }
    }
    val send = {
        if (talk.pieces.isNotEmpty() || !giving.gives()) {
            following.follows = true
            actions.send()
        }
    }
    Column(
        modifier
            .fillMaxSize()
            .background(colors.sheet)
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)),
    ) {
        if (roomOverKeyboard()) {
            val place = facts(talk.computer?.name?.takeIf { talk.several }, talk.folder?.let(::folderName)).map { it.copy(givesWay = true) }
            BoxWithConstraints {
                TopBar(
                    talk.title,
                    text(R.string.back),
                    actions.back,
                    under = {
                        val computer = talk.computer
                        if (computer != null && !computer.there) {
                            LinkLine(computer, lines = 2)
                        } else {
                            Facts(place, color = colors.muted, style = Type.meta, lines = 1)
                        }
                    },
                    end = {
                        val beside = talk.side && maxWidth >= ROOM_FOR_SIDE && !largeText
                        if (beside) IconAct(Icons.Side, text(R.string.side_open), actions.side, tint = colors.muted)
                        UsageRing(about?.use, about?.plan, look)
                        val further =
                            listOfNotNull(
                                Further(text(R.string.side_chat), Icons.Side, actions.side).takeIf { talk.side && !beside },
                                Further(text(R.string.goal_set), Icons.Goal) { goal = true }.takeIf { talk.listed && there && aims == null },
                                Further(text(R.string.changes), Icons.Changes) { actions.changes(null) }.takeIf { talk.folder != null && there },
                                Further(text(R.string.rename_task), Icons.Pen) { renames = true }.takeIf { talk.listed && there },
                                Further(text(R.string.archive), Icons.Archive) { actions.archive(talk.title) }.takeIf { talk.done },
                            )
                        OffersAct(further)
                    },
                )
            }
            Hairline()
        }
        Box(Modifier.weight(1f).fillMaxWidth()) {
            val state = talk.conversation?.state
            when {
                talk.cells.isNotEmpty() || talk.outgoing.isNotEmpty() -> {
                    Cells(talk, following, actions, onStep = { step = it }, onOtherModel = {
                        goesOnIn = it
                        actions.ways.models()
                    })
                }

                state == Reading.Refused -> {
                    Instead(text(R.string.conversation_refused), text(R.string.try_again), actions.openAgain)
                }

                state == Reading.Gone -> {
                    Instead(text(R.string.conversation_gone))
                }

                state == Reading.Opening && talk.computer?.there == true -> {
                    Row(Modifier.align(Alignment.TopCenter).padding(top = 48.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                        WorkingMark(color = colors.muted)
                        Text(text(R.string.opening), color = colors.muted, style = Type.body)
                    }
                }
            }
            ToEnd(following, Modifier.align(Alignment.BottomCenter))
        }
        if (field != null && (talk.conversation?.state != Reading.Gone || talk.cells.isEmpty())) {
            Foot(talk, field, actions, keys, send, giving, picks, { picks = it }, onProgress = { plans = true }, onGoal = { goal = true }, onUsage = look)
        } else if (field != null) {
            Text(
                text(R.string.conversation_gone),
                Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom)).padding(20.dp),
                color = colors.muted,
                style = Type.body,
                textAlign = TextAlign.Center,
            )
        }
    }
    step?.let { opened ->
        // What is open grows while it runs.
        val now = remember(talk.cells, opened) { talk.cells.firstRow(opened.id) ?: opened }
        StepSheet(now, onClose = { step = null })
    }
    if (uses) {
        UsageSheet(about?.use, about?.cache, about?.plan, talk.usage, actions.usage.copy(compact = compact)) { uses = false }
    }
    val progress = about?.progress
    if (plans && progress != null) ProgressSheet(progress, talk.computer?.there == true) { plans = false }
    goesOnIn?.let { turn ->
        val pick = { provider: String, model: String ->
            goesOnIn = null
            actions.ways.goOnIn(turn, provider, model)
        }
        ModelsSheet(talk.ways.models, pick, actions.ways.models) { goesOnIn = null }
    }
    // With the next request the list may go, and one that comes later is not to open by itself.
    LaunchedEffect(progress == null) { if (progress == null) plans = false }
}

/** Whether this command can be given here now. */
private fun Talk.takes(command: Command): Boolean {
    val there = computer?.there == true
    return when (command) {
        Command.New, Command.Archived -> true
        Command.Model, Command.Effort -> there && model.holds != null
        Command.Ultracode -> there && model.ultracode != null
        Command.Goal -> there && listed
        Command.Side -> side
        Command.Compact -> usage.compacts && !usage.compacting
        Command.Clear -> clears
        Command.Context -> conversation?.about?.use != null
        else -> there
    }
}

private fun List<Cell>.firstRow(id: String): Row? = firstNotNullOfOrNull { cell ->
    when (cell) {
        is Cell.Steps -> cell.rows.find { it.id == id }
        is Cell.Helper -> cell.row.takeIf { it.id == id }
        else -> null
    }
}

@Composable
private fun Cells(talk: Talk, following: Following, actions: TalkActions, onStep: (Row) -> Unit, onOtherModel: (turn: String) -> Unit) {
    val list = following.list
    val about = talk.conversation?.about
    val on = about?.ways
    val ways =
        on?.let {
            WaysBelow(timed = about.goesOnAt != null || on.ways.any { it is WayOn.WhenReset }) {
                val take = { way: WayOn -> if (way == WayOn.OtherModel) onOtherModel(on.turn) else actions.ways.take(on.turn, way) }
                Ways(on, talk.ways, talk.computer?.there == true, take, Modifier.calmTaps(list))
            }
        }
    val cells = talk.cells
    val older = about?.older ?: Older.Nothing
    val above = if (older == Older.Reading || older == Older.Failed) 1 else 0
    KeepsEnd(following, above + cells.size + talk.outgoing.size + 1, remember(cells, talk.outgoing) { Any() })
    WhenOther(remember(cells.firstOrNull()?.key) { Any() }) {
        following.hold(cells.withIndex().associate { (at, cell) -> cell.key to at + above })
    }
    val there = talk.computer?.there == true
    val near by remember(list) { derivedStateOf { list.firstVisibleItemIndex < NEAR } }
    LaunchedEffect(near, older, there, cells.size) { if (near && there && older == Older.More) actions.readOlder() }
    LazyColumn(
        // The keyboard and a request take room from below: the end stays in sight then too.
        Modifier.fillMaxSize().onSizeChanged { following.keep() },
        list,
        PaddingValues(top = 8.dp, bottom = 8.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        if (above > 0) item("earlier") { Earlier(older == Older.Failed, actions.readOlder.takeIf { there }) }
        itemsIndexed(cells, key = { _, cell -> cell.key }, contentType = { _, cell -> cell::class }) { place, cell ->
            val gap = remember(cells.getOrNull(place - 1), cell) { gapAbove(cells.getOrNull(place - 1), cell) }
            val place = Modifier.widthIn(max = ReadingColumn).padding(horizontal = Edge).padding(top = gap.dp)
            if (cell is Cell.Sent) {
                SentCard(cell.sent, talk.sent, talk.computer?.there == true, actions.sent, place.calmTaps(list))
            } else {
                CellView(
                    cell,
                    talk.computer?.id.orEmpty(),
                    onStep,
                    actions.open,
                    place,
                    ways.takeIf { cell.key == on?.row },
                    actions.changes,
                    acts = { MessageActs(it.key, it.text, it.returns, talk.rests && talk.undo == null, talk.returns, actions.returns) },
                    branch = { BranchAct(it.key, talk.rests && talk.undo == null, talk.returns, actions.returns) },
                )
            }
        }
        itemsIndexed(talk.outgoing, key = { _, one -> "outgoing/${one.id}" }) { place, one ->
            val gap = if (place == 0 && cells.lastOrNull() !is Cell.Bubble) 28 else 10
            OutgoingBubble(
                one,
                { actions.again(one.id) },
                { actions.takeBack(one.id) },
                { actions.withoutFiles(one.id) },
                actions.files,
                one.files.map { talk.states[it.id] ?: if (it.landed) PieceState.There else PieceState.Going(null) },
                Modifier.widthIn(max = ReadingColumn).padding(horizontal = Edge).padding(top = gap.dp),
            )
        }
        item("end") { Spacer(Modifier.size(1.dp)) }
    }
}

/** With fewer entries than this above what is read, earlier messages are read in. */
private const val NEAR = 12

/** What stands above the first message while the ones before it are on their way, or when they did not come. */
@Composable
private fun Earlier(failed: Boolean, onAgain: (() -> Unit)?) {
    val colors = Coy.colors
    Column(Modifier.fillMaxWidth().padding(horizontal = Edge, vertical = 12.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            if (!failed) WorkingMark(size = 12.dp, color = colors.muted)
            Text(text(if (failed) R.string.earlier_failed else R.string.earlier_loading), color = colors.muted, style = Type.meta, textAlign = TextAlign.Center)
        }
        if (failed && onAgain != null) Act(text(R.string.try_again), onAgain, look = Look.Bare)
    }
}

/** Has [following] go by what the person does with its list, which is about to have so many entries ([ends]) and to say [what]. */
@Composable
internal fun KeepsEnd(following: Following, ends: Int, what: Any) {
    val list = following.list
    following.ends = ends
    // Runs after the new cells were composed and before they are laid out.
    WhenOther(what) { following.keep() }
    LaunchedEffect(following) {
        list.interactionSource.interactions.collect { if (it is DragInteraction.Start) following.follows = false }
    }
    LaunchedEffect(following) {
        snapshotFlow { !list.isScrollInProgress && !list.canScrollForward && list.layoutInfo.totalItemsCount > 0 }.collect { atEnd ->
            if (atEnd) following.follows = true
        }
    }
}

/** Runs [effect] when [key] is another one than the last time, before the layout. */
@Composable
private fun WhenOther(key: Any, effect: () -> Unit) {
    val done = remember { arrayOfNulls<Any>(1) }
    SideEffect {
        if (done[0] !== key) {
            done[0] = key
            effect()
        }
    }
}

@Composable
private fun Instead(what: String, action: String? = null, onAction: () -> Unit = {}) {
    Column(Modifier.fillMaxSize().padding(32.dp), Arrangement.spacedBy(14.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
        Text(what, color = Coy.colors.muted, style = Type.body, textAlign = TextAlign.Center)
        if (action != null) Act(action, onAction)
    }
}

/** The way back to the end, for whoever has read further up. */
@Composable
internal fun ToEnd(following: Following, modifier: Modifier) {
    val scope = rememberCoroutineScope()
    val moves = LocalMotion.current
    val shown = !following.follows && following.list.canScrollForward
    val button = @Composable {
        val colors = Coy.colors
        Pressable(
            {
                scope.launch {
                    val list = following.list
                    val end = list.layoutInfo.totalItemsCount - 1
                    // From far away it goes most of the way at once: nobody reads what flies past.
                    if (end - list.firstVisibleItemIndex > 12) list.scrollToItem((end - 6).coerceAtLeast(0))
                    if (moves) list.animateScrollToItem(end) else list.scrollToItem(end)
                    following.follows = true
                }
            },
            Modifier.padding(12.dp).shadow(6.dp, CircleShape).border(1.dp, colors.border, CircleShape),
            shape = CircleShape,
            plate = if (colors.dark) colors.layer2 else colors.base,
        ) {
            Row(Modifier.heightIn(min = TouchSize - 4.dp).padding(start = 14.dp, end = 18.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
                Glyph(Icons.Down, size = 17.dp)
                Text(text(R.string.to_end), style = Type.button)
            }
        }
    }
    if (moves) {
        AnimatedVisibility(shown, modifier, fadeIn() + scaleIn(initialScale = 0.9f), fadeOut() + scaleOut(targetScale = 0.9f)) { button() }
    } else if (shown) {
        Box(modifier) { button() }
    }
}

/** From this width on the title keeps its room beside three buttons. */
private val ROOM_FOR_SIDE = 384.dp

/** As much wider than the text on a tablet as on a phone. */
internal val FOOT = ReadingColumn - 24.dp

/** What the keyboard has to leave of the screen for the bar at the top, one line and a message as long as the field shows. */
private val ROOM_TO_TELL = 460.dp

/** What stands below the conversation and never scrolls away: a request, what waits, and the field. */
@Composable
private fun Foot(
    talk: Talk,
    field: TextFieldState,
    actions: TalkActions,
    keys: Keys,
    onSend: () -> Unit,
    giving: Giving,
    picks: Boolean,
    onPicks: (Boolean) -> Unit,
    onProgress: () -> Unit,
    onGoal: () -> Unit,
    onUsage: () -> Unit,
) {
    val colors = Coy.colors
    val typing = WindowInsets.ime.getBottom(LocalDensity.current) > 0
    Column(
        Modifier
            .fillMaxWidth()
            .background(
                colors.sheet,
            ).windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom))
            .padding(horizontal = 12.dp)
            .padding(bottom = 10.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        val ask = talk.asks.firstOrNull()
        val there = talk.computer?.there == true
        // A request takes the room that a large text leaves, and comes first. What a computer that is away was to do by now nobody knows.
        val now = rememberNow(MINUTES_MS)
        // Where nothing but the field has room, only a request stands over it.
        val room = roomOverKeyboard(if (largeText && talk.pieces.isNotEmpty()) 460.dp else 300.dp)
        // The agent waits for the answer to a request, and nothing for the one about the hooks: that comes after it.
        val hooks = rememberHookOver(talk.hooks.takeIf { room && ask == null })
        val asks = ask != null || hooks.ask != null
        val plan = talk.conversation?.about?.goesOnAt?.takeIf { room && !(asks && largeText) && (there || it > now) }
        // While it waits nobody is at the steps. Where there is room for one of the two lines it is the one that says when that changes.
        val roomForBoth = plan == null || !(typing || largeText)
        val progress = talk.conversation?.about?.progress?.takeIf { room && !(asks && largeText) && roomForBoth }
        // While the person types there is room for one line, and the ring says that it works.
        // At a computer that is away nobody knows what goes on: the top says since when.
        if (room && ask == null && (talk.working || talk.usage.compacting) && there && !(typing && progress != null)) {
            WorkLine(talk.doing, Modifier.padding(top = 6.dp, bottom = 2.dp).widthIn(max = FOOT))
        }
        // Over the keyboard a large text has room for what is written and for little else.
        val waiting = if (room && !(typing && largeText)) talk.conversation?.about?.waiting.orEmpty() else emptyList()
        // At a computer that is away nobody knows what still goes on.
        val runs = talk.conversation?.about?.runs.orEmpty().takeIf { there && room && !(typing && largeText) }.orEmpty()
        // What it works towards, over how far it is with that.
        val goal = talk.conversation?.about?.goal?.takeIf { room && !(asks && largeText) && !(typing && progress != null) }
        // Over all that stands still between two turns, where the line of a turn is too: when it comes, neither the field nor anything else
        // that can be touched moves. It has room over one other line at most. Over the keyboard and at a large text it stands alone or not at
        // all, and only where the longest message loses nothing by it.
        val others = runs.size + listOfNotNull(goal, progress).size
        val place = roomOverKeyboard(ROOM_TO_TELL) && !(typing && largeText) && others < (if (typing || largeText) 1 else 2)
        val gone = rememberCacheGone(talk.cacheToTell.takeIf { place })
        if (gone != null) CacheLine(gone, onUsage, Modifier.widthIn(max = FOOT))
        if (runs.isNotEmpty()) RunLines(runs, talk.runs, actions.stopRun, Modifier.widthIn(max = FOOT))
        if (waiting.isNotEmpty()) Later(waiting)
        if (ask != null) {
            if (typing) AskStrip(ask, Modifier.padding(top = 6.dp)) { actions.request(ask.request.ref) } else AskPanel(ask, talk, actions)
        }
        HookOver(hooks, line = typing, Modifier.padding(top = 8.dp, bottom = 2.dp).widthIn(max = FOOT))
        talk.usage.uncompacted?.takeIf { !talk.usage.compacting }?.let {
            val place = Modifier.padding(top = 8.dp, bottom = 2.dp).widthIn(max = FOOT)
            Notice(text(R.string.compact_failed), it.why, place, text(R.string.ok), actions.usage.uncompactedRead)
        }
        talk.trouble?.let { TroubleOfFile(it, actions.sent.troubleRead, Modifier.padding(top = 8.dp, bottom = 2.dp).widthIn(max = FOOT)) }
        ReturnCard(talk.undo, talk.returns, there, actions.returns, Modifier.padding(top = 8.dp).widthIn(max = FOOT))
        if (goal != null) GoalLine(goal, GoalAround(there, talk.rests && runs.isEmpty()), onGoal, Modifier.widthIn(max = FOOT))
        if (progress != null) ProgressLine(progress, there, typing, onProgress, Modifier.widthIn(max = FOOT))
        // Below the steps, as on the desktop: what the person can do something about lies nearer to the thumb.
        if (plan != null) WaitLine(plan, talk.ways, there, typing, actions.ways.stopWaiting, Modifier.widthIn(max = FOOT))
        if (talk.unasked != null) UnaskedLine(talk.unasked, Modifier.padding(top = 6.dp).widthIn(max = FOOT))
        giving.refused?.let { UnaskedLine(it, Modifier.padding(top = 6.dp).widthIn(max = FOOT)) }
        val where = text(if (talk.metered) R.string.file_into_folder_metered else R.string.file_into_folder)
        // A computer that is away takes no other model, and before it has said which one it is there is nothing to change.
        val model = @Composable { _: Boolean ->
            Row(Modifier.padding(start = 10.dp, end = 10.dp, bottom = 4.dp), Arrangement.spacedBy(8.dp)) {
                ModelChip(talk.model, Modifier.weight(1f, fill = false)) { onPicks(true) }
                UltracodeChip(talk.model, short = largeText) { onPicks(true) }
            }
        }
        val damage = talk.conversation?.about?.damage
        if (damage != null) {
            DamageCard(damage, talk.mending, there, actions.damage, Modifier.padding(top = 8.dp).widthIn(max = FOOT))
            return@Column
        }
        Composer(
            field,
            text(R.string.message_hint),
            FieldFiles(talk.pieces, there, where, actions.dropPiece, actions.files, actions.add),
            onSend,
            Modifier.padding(top = if (progress == null && plan == null) 6.dp else 0.dp).widthIn(max = FOOT),
            onStop = actions.stop.takeIf { talk.working && there },
            covered = picks || hooks.whole,
            names = actions.names.takeIf { there },
            keys = keys,
            commands = giving.commands,
            under = model.takeIf { there && talk.model.chosen != null },
        )
        if (picks) ModelSheet(talk.model, actions.model) { onPicks(false) }
    }
}

/** What the agent does now, and for how long it has. */
@Composable
internal fun WorkLine(doing: Doing?, modifier: Modifier = Modifier) {
    val resources = LocalResources.current
    val core = remember(resources) { CoreText(resources) }
    val now = rememberNow()
    val words = doing?.let { core.doing(it, null, now) } ?: listOf(text(R.string.working))
    Row(
        modifier.fillMaxWidth().padding(horizontal = 10.dp),
        Arrangement.spacedBy(8.dp),
        Alignment.CenterVertically,
    ) {
        WorkingMark(size = 14.dp)
        Facts(words.map { Fact(it) }, color = Coy.colors.muted, style = Type.meta)
    }
}

/** The messages that the agent gets at its next step. */
@Composable
private fun Later(waiting: List<Waiting>) {
    val colors = Coy.colors
    Column(Modifier.widthIn(max = FOOT).fillMaxWidth().padding(start = 10.dp, end = 10.dp, top = 8.dp, bottom = 2.dp), Arrangement.spacedBy(4.dp)) {
        Text(text(R.string.later_messages), color = colors.muted, style = Type.label)
        waiting.take(3).forEach { one ->
            val (words, files) = remember(one) { namedIn(one.text.trim()) }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                BesideLine(Type.body) { Glyph(Icons.Clock, size = 16.dp, tint = colors.muted) }
                // One without either has pictures alone.
                val said = words.ifEmpty { files.joinToString(", ") }.ifEmpty { text(R.string.photos) }
                Text(said, Modifier.weight(1f), style = Type.body, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
        }
        if (waiting.size > 3) Text("+${waiting.size - 3}", color = colors.muted, style = Type.meta)
    }
}

/** A request over the field. It takes at most half of the screen: the conversation says what it is about. */
@Composable
private fun AskPanel(ask: Ask, talk: Talk, actions: TalkActions) {
    val colors = Coy.colors
    val request = ask.request
    val asks = request.asks
    val highest = LocalWindowInfo.current.containerDpSize.height * 0.36f
    val target = (asks as? Asks.Leave)?.target ?: (asks as? Asks.Command)?.question
    var uncut by remember(target) { mutableStateOf(if (target == null) true else null) }
    // The panel scrolls when it has no room for all of it: then the lines may be whole, and some of them below the edge.
    var room by remember { mutableIntStateOf(0) }
    var ends by remember(target) { mutableIntStateOf(0) }
    val above = 12.dp
    Card(Modifier.padding(top = 8.dp, bottom = 2.dp).widthIn(max = FOOT).calmTaps(), padding = 0.dp) {
        Pressable({ actions.request(request.ref) }, Modifier.fillMaxWidth(), says = text(R.string.request_whole)) {
            Column(
                Modifier
                    .heightIn(max = highest)
                    .onSizeChanged {
                        room = it.height
                    }.verticalScroll(rememberScrollState())
                    .padding(start = 14.dp, end = 14.dp, top = above, bottom = 10.dp),
                Arrangement.spacedBy(8.dp),
            ) {
                Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                    Glyph(asks.icon, size = 18.dp, tint = colors.warning)
                    Facts(asks.facts(), Modifier.weight(1f), style = Type.label, lines = 1)
                    if (talk.asks.size > 1) Text("1/${talk.asks.size}", color = colors.muted, style = Type.meta)
                    Glyph(Icons.Right, size = 18.dp, tint = colors.muted)
                }
                val placed = Modifier.onPlaced { ends = (it.positionInParent().y + it.size.height).roundToInt() }
                when (asks) {
                    is Asks.Leave -> {
                        asks.target?.let { Target(it, lines = 4, placed, asks.change) { whole -> uncut = whole } }
                    }

                    is Asks.Command -> {
                        Asked(asks, lines = 6, placed) { whole -> uncut = whole }
                    }

                    is Asks.Questions -> {
                        Text(asks.questions[0].text, style = Type.entry)
                    }

                    is Asks.AtTheComputer -> {
                        Text(asks.about(), style = Type.entry)
                    }
                }
                request.reason
                    ?.takeIf {
                        asks is Asks.Leave
                    }?.let { Text(it, color = colors.muted, style = Type.body, maxLines = 3, overflow = TextOverflow.Ellipsis) }
            }
        }
        Deciding(
            request,
            ask.fate,
            talk.computer,
            uncut?.let { it && ends + with(LocalDensity.current) { above.roundToPx() } <= room },
            { actions.decide(request.ref, it) },
            { actions.request(request.ref) },
            Modifier.fillMaxWidth().padding(start = 10.dp, end = 10.dp, top = 2.dp, bottom = 10.dp),
        )
    }
}

/** While the person types there is room for a line only. [first]: what is to be known before what it is about. */
@Composable
internal fun AskStrip(ask: Ask, modifier: Modifier = Modifier, first: String? = null, onOpen: () -> Unit) {
    val colors = Coy.colors
    Pressable(onOpen, modifier.widthIn(max = FOOT).fillMaxWidth(), shape = InnerShape, plate = colors.warningPlate) {
        Row(
            Modifier.heightIn(min = TouchSize).padding(horizontal = 14.dp).semantics { liveRegion = LiveRegionMode.Polite },
            Arrangement.spacedBy(8.dp),
            Alignment.CenterVertically,
        ) {
            Glyph(ask.request.asks.icon, size = 18.dp, tint = colors.warning)
            Facts(facts(first) + ask.request.asks.facts(), Modifier.weight(1f), style = Type.label, lines = 1)
            Glyph(Icons.Right, size = 18.dp, tint = colors.muted)
        }
    }
}
