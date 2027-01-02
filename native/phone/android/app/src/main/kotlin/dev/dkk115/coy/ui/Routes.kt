package dev.dkk115.coy.ui

import android.content.res.Resources
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalResources
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.R
import dev.dkk115.coy.core.LocalNetwork
import dev.dkk115.coy.core.Refusal
import dev.dkk115.coy.core.RefusedException
import dev.dkk115.coy.model.Ask
import dev.dkk115.coy.model.Asks
import dev.dkk115.coy.model.Cache
import dev.dkk115.coy.model.Cells
import dev.dkk115.coy.model.ChangesOf
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.Content
import dev.dkk115.coy.model.Conversation
import dev.dkk115.coy.model.Damage
import dev.dkk115.coy.model.Fate
import dev.dkk115.coy.model.GoalAct
import dev.dkk115.coy.model.Here
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.ModelChoice
import dev.dkk115.coy.model.ModelsRead
import dev.dkk115.coy.model.Net
import dev.dkk115.coy.model.NoWay
import dev.dkk115.coy.model.PieceState
import dev.dkk115.coy.model.Reading
import dev.dkk115.coy.model.RequestRef
import dev.dkk115.coy.model.Session
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.StartContext
import dev.dkk115.coy.model.Turn
import dev.dkk115.coy.model.Uncleared
import dev.dkk115.coy.model.Uncompacted
import dev.dkk115.coy.model.WayOn
import dev.dkk115.coy.model.Work
import dev.dkk115.coy.model.find
import dev.dkk115.coy.model.homeOf
import dev.dkk115.coy.model.state
import dev.dkk115.coy.store.ModelsThere
import dev.dkk115.coy.store.Outgoing
import dev.dkk115.coy.store.Passing
import dev.dkk115.coy.store.Piece
import dev.dkk115.coy.store.Slot
import dev.dkk115.coy.store.giveBack
import dev.dkk115.coy.store.randomId
import dev.dkk115.coy.store.take
import dev.dkk115.coy.store.unseen
import dev.dkk115.coy.ui.conversation.ConversationScreen
import dev.dkk115.coy.ui.conversation.DamageActions
import dev.dkk115.coy.ui.conversation.FieldFiles
import dev.dkk115.coy.ui.conversation.GoalActions
import dev.dkk115.coy.ui.conversation.Mending
import dev.dkk115.coy.ui.conversation.Names
import dev.dkk115.coy.ui.conversation.RunsAsked
import dev.dkk115.coy.ui.conversation.SentShown
import dev.dkk115.coy.ui.conversation.ShownPiece
import dev.dkk115.coy.ui.conversation.Talk
import dev.dkk115.coy.ui.conversation.TalkActions
import dev.dkk115.coy.ui.conversation.UsageActions
import dev.dkk115.coy.ui.conversation.UsageAsked
import dev.dkk115.coy.ui.conversation.WaysActions
import dev.dkk115.coy.ui.conversation.WaysAsked
import dev.dkk115.coy.ui.conversation.sentShown
import dev.dkk115.coy.ui.files.fileActions
import dev.dkk115.coy.ui.files.rememberOpenings
import dev.dkk115.coy.ui.find.FindActions
import dev.dkk115.coy.ui.find.FindScreen
import dev.dkk115.coy.ui.home.HomeActions
import dev.dkk115.coy.ui.home.HomeScreen
import dev.dkk115.coy.ui.home.title
import dev.dkk115.coy.ui.hooks.rememberHookAsk
import dev.dkk115.coy.ui.hooks.rememberProjectChoice
import dev.dkk115.coy.ui.parts.ModelActions
import dev.dkk115.coy.ui.parts.ModelField
import dev.dkk115.coy.ui.parts.rememberLeave
import dev.dkk115.coy.ui.request.RequestActions
import dev.dkk115.coy.ui.request.RequestAwaited
import dev.dkk115.coy.ui.request.RequestScreen
import dev.dkk115.coy.ui.settings.offer
import dev.dkk115.coy.ui.side.Unasked
import dev.dkk115.coy.ui.side.besideIn
import dev.dkk115.coy.ui.task.NextTask
import dev.dkk115.coy.ui.task.TaskActions
import dev.dkk115.coy.ui.task.TaskField
import dev.dkk115.coy.words.text
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

// Between the state that lives as long as the app and the screens, which know only what they are given.

/** Runs [call]; a computer that says no has told the person so elsewhere, or there is nothing they could do. */
private fun CoyApp.asking(call: suspend () -> Unit) {
    scope.launch {
        try {
            call()
        } catch (_: RefusedException) {
        }
    }
}

@Composable
internal fun HomeRoute(app: CoyApp, places: Places, wide: Boolean, next: NextTask, modifier: Modifier = Modifier) {
    val computers by app.cores.computers.collectAsStateWithLifecycle()
    val fates by app.cores.fates.collectAsStateWithLifecycle()
    val outgoing by app.outbox.all.collectAsStateWithLifecycle()
    val home = remember(computers, fates, outgoing) { homeOf(computers, fates, outgoing) }
    val trouble by app.computers.trouble.collectAsStateWithLifecycle()
    val passing by app.porter.passing.collectAsStateWithLifecycle()
    val archived by app.putAway.last.collectAsStateWithLifecycle()
    val update by app.updates.state.collectAsStateWithLifecycle()
    val renewed by app.updates.arrived.collectAsStateWithLifecycle()
    val network = rememberLeave(LocalNetwork.PERMISSION) { app.network.look() }
    val open = remember(computers) { computers.filter { it.link !is Link.Ended } }
    val focus = LocalFocusManager.current
    val task =
        rememberTask(app, open, next, passing.net == Net.Metered, places::go) {
            next.keys.leave(focus)
            places.goFromHome(Place.Starting(it))
        }
    val go = if (wide) places::goFromHome else places::go
    val actions =
        remember(app, places, wide, network) {
            HomeActions(
                open = { go(Place.Talk(it)) },
                request = { go(Place.Asked(it)) },
                decide = { ref, decision -> app.cores.decide(ref, decision) },
                openStarting = { go(Place.Starting(it)) },
                older = { app.cores.computers.value.filter { it.more && it.there }.forEach { computer -> app.asking { app.cores.more(computer.id) } } },
                connectAgain = app.cores::again,
                settings = { go(Place.Settings) },
                find = { go(Place.Find) },
                rename = { ref, title -> app.asking { app.cores.rename(ref, title) } },
                connect = { places.go(Place.Pairing) },
                allowNetwork = network.ask,
                troubleRead = app.computers::forgetTrouble,
                answerFiles = { question, reply -> app.porter.answer(question.files.map { it.ref }, reply, question.metered) },
                files = { go(Place.Files(it)) },
                archive = {
                    // On a tablet it may be the one that is open beside the list.
                    if (Place.Talk(it.ref) in places.stack) places.home()
                    app.putAway.archive(it.ref, it.title)
                },
                takeBack = app.putAway::back,
                archivedSeen = app.putAway::seen,
                renewedSeen = app.updates::arrivalSeen,
                update = { go(Place.About) }.takeIf { app.updates.possible },
            )
        }
    HomeScreen(
        home,
        task,
        actions,
        modifier,
        chosen = (places.stack.lastOrNull { it is Place.Talk } as? Place.Talk)?.ref.takeIf { wide },
        trouble,
        network.refusedForGood,
        passing.questions,
        passing.traffic,
        archived,
        newer = update.offer != null || computers.any { it.there && it.untoldSince == null && it.update?.news != null },
        renewed = renewed,
    )
}

/** The field for a new task; null while none of the computers is [open] to one. */
@Composable
private fun rememberTask(app: CoyApp, open: List<Computer>, next: NextTask, metered: Boolean, go: (Place) -> Unit, onStarted: (String) -> Unit): TaskField? {
    val computer = open.find { it.id == next.computer } ?: open.find { it.there } ?: open.firstOrNull() ?: return null
    val projects = rememberProjectChoice(app, computer.id)
    val words = remember(app) { app.drafts.task() }
    val pieces by app.attaching.all.collectAsStateWithLifecycle()
    val model = rememberModel(app, computer, next.ultracode)
    var unasked by rememberUnasked(words)
    val actions =
        TaskActions(
            // The folders of one computer are not those of another.
            computer = { next.starts(it, next.folder.takeIf { _ -> it == computer.id }) },
            folder = { next.starts(computer.id, it) },
            folders = projects::ask,
            browse = { go(Place.Folders(computer.id)) },
            start = start@{
                unasked = Unasked.NoTask.takeIf { besideIn(words.text) != null }
                if (unasked != null) return@start
                val id = app.outbox.start(computer.id, next.folder, words.take().trim(), app.attaching.take(Slot.Task), model.chosen, next.ultracode)
                next.anew()
                onStarted(id)
            },
            model =
                ModelActions(
                    look = { app.models.look(computer.id) },
                    pick = { choice, done ->
                        app.models.choose(computer.id, choice)
                        done()
                    },
                    ultracode = { next.ultracode = it },
                ),
            page = { go(Place.Config(computer.id, it)) },
            hooks = { go(Place.Hooks(computer.id)) },
            find = { go(Place.Find) },
        )
    val files =
        FieldFiles(
            // A file goes once there is a task: until then nothing is on its way that could be told of.
            pieces[Slot.Task].orEmpty().map { ShownPiece(it, PieceState.There) },
            computer.there,
            text(if (metered) R.string.file_into_task_folder_metered else R.string.file_into_task_folder),
            drop = { app.attaching.drop(Slot.Task, it) },
            show = null,
            rememberAdding(app, Slot.Task, metered),
        )
    return TaskField(
        words,
        computer,
        next.folder,
        open,
        projects.folders,
        files,
        actions,
        next.keys,
        rememberStart(app, computer, next.folder, model.chosen, next.ultracode),
        model,
        rememberNames(app, computer.id, Here.NewTask(next.folder), project = next.folder != null),
        unasked,
        rememberHookAsk(app, computer, Here.NewTask(next.folder)),
    )
}

/** Why what stands in [field] did not go to the side chat, until something else stands there. */
@Composable
private fun rememberUnasked(field: TextFieldState): MutableState<Unasked?> {
    val why = remember(field) { mutableStateOf<Unasked?>(null) }
    LaunchedEffect(field) { snapshotFlow { field.text.toString() }.drop(1).collect { why.value = null } }
    return why
}

@Composable
private fun rememberNames(app: CoyApp, computer: String, here: Here, project: Boolean): Names = remember(app, computer, here, project) {
    Names({ app.cores.skills(computer, here) }, if (project) ({ app.cores.projectFiles(computer, here, it) }) else null)
}

/** The model of a new task. One that the computer has no more is forgotten: a task on it would not start. */
@Composable
private fun rememberModel(app: CoyApp, computer: Computer, ultracode: Boolean?): ModelField {
    val all by app.models.all.collectAsStateWithLifecycle()
    val chosen by app.models.chosen.collectAsStateWithLifecycle()
    LaunchedEffect(app, computer.id, computer.there) { if (computer.there) app.models.look(computer.id) }
    val there = all[computer.id] ?: ModelsThere()
    val known = (there.models as? ModelsRead.Known)?.all
    val choice = chosen[computer.id]?.takeIf { known.isNullOrEmpty() || known.find(it) != null }
    // One that says nothing of it may be too old to have it.
    return ModelField(there.models, choice, there.usual, ultracode = there.ultracode?.let { ultracode ?: it })
}

/** So long servers of the computer are given to connect, before it is asked once more what a task would begin with, and so many times. */
private const val CONNECTING_MS = 3_000L
private const val CONNECTING_TIMES = 10

/** What a task in [folder] would begin with. It is asked for anew whenever the first page comes up: the settings may have changed it. */
@Composable
private fun rememberStart(app: CoyApp, computer: Computer, folder: String?, model: ModelChoice?, ultracode: Boolean?): StartContext? {
    // How much it is to think changes nothing of it.
    val on = model?.copy(effort = null)
    var start by remember(computer.id, folder, on, ultracode) { mutableStateOf<StartContext?>(null) }
    LaunchedEffect(app, computer.id, computer.there, folder, on, ultracode) {
        if (!computer.there) return@LaunchedEffect
        repeat(CONNECTING_TIMES) {
            start =
                try {
                    app.cores.startingContext(computer.id, folder, on, ultracode)
                } catch (_: RefusedException) {
                    null
                }
            if (start?.waiting.isNullOrEmpty()) return@LaunchedEffect
            delay(CONNECTING_MS)
        }
    }
    return start
}

/** The files that a conversation speaks of: its messages, and the cards of those that an agent has sent. */
private data class SpokenFiles(
    /** Those of the message that is being written. */
    val pieces: List<ShownPiece> = emptyList(),
    val states: Map<String, PieceState> = emptyMap(),
    val metered: Boolean = false,
    val sent: SentShown = SentShown(),
)

/** The transfers that the cards of a conversation are about. */
private fun CoyApp.transfersOf(ref: SessionRef): Flow<Set<String>> = cores
    .conversation(ref)
    .map { talk -> talk.rows.flatMapTo(HashSet<String>()) { row -> (row.content as? Content.Sent)?.files.orEmpty().mapNotNull { it.transfer } } }
    .distinctUntilChanged()

private fun CoyApp.spokenOf(ref: SessionRef): Flow<SpokenFiles> {
    val messages = combine(attaching.all, outbox.all, ::Pair)
    val computer = cores.computers.map { all -> all.find { it.id == ref.computer } }.distinctUntilChanged()
    return combine(porter.passing, messages, transfersOf(ref), computer, porter.steady) { passing, (pieces, outgoing), sent, at, steady ->
        spoken(ref, passing, pieces, outgoing).copy(sent = sentShown(passing, { steady[it.ref] }, at, sent))
    }.distinctUntilChanged()
}

private fun spoken(ref: SessionRef, passing: Passing, pieces: Map<Slot, List<Piece>>, outgoing: List<Outgoing>): SpokenFiles {
    // A picture goes within the message, and no transfer knows of it.
    fun state(piece: Piece) = if (piece.inside != null) PieceState.There else piece.state(passing.files[ref.computer], passing.ready.keys)
    fun shown(piece: Piece) = state(piece).let { ShownPiece(piece, it, (it as? PieceState.Going)?.file?.let(passing::turn) ?: Turn.Nobody) }
    val waiting = outgoing.filter { it.ref == ref }.flatMap { it.files }
    return SpokenFiles(pieces[Slot.Talk(ref)].orEmpty().map(::shown), waiting.associate { it.id to state(it) }, passing.net == Net.Metered)
}

/** Asks about what a conversation uses, and knows how that goes. */
@Stable
private class UsageLook(private val app: CoyApp, private val ref: SessionRef) {
    var asked by mutableStateOf(UsageAsked())
        private set

    /** What the core has is enough for whoever looks. [anew]: the person wants to hear it from the provider. */
    fun ask(anew: Boolean) {
        if (asked.asking) return
        asked = asked.copy(asking = true, unread = false)
        app.scope.launch {
            val failed = refused { app.cores.askPlan(ref, anew) }
            asked = asked.copy(asking = false, unread = failed && anew)
        }
    }

    fun sizes() {
        asked = asked.copy(unset = false)
        // Without them there is nothing to choose, and all else is there.
        app.asking { app.cores.readSizes(ref) }
    }

    fun compact() {
        if (asked.compacting) return
        asked = asked.copy(compactingSince = System.currentTimeMillis(), compacting = true, uncompacted = null)
        app.scope.launch {
            val failed =
                try {
                    app.cores.compact(ref)
                } catch (refused: RefusedException) {
                    // Without an answer it may well go on there, and the computer tells of it once it is back.
                    Uncompacted(null).takeIf { refused.why == Refusal.Refused }
                }
            asked = asked.copy(compactingSince = null, compacting = false, uncompacted = failed)
        }
    }

    fun clear() {
        if (asked.clearing) return
        asked = asked.copy(clearing = true, uncleared = null)
        app.scope.launch {
            val failed =
                try {
                    Uncleared.Empty.takeUnless { app.cores.clearContext(ref) }
                } catch (refused: RefusedException) {
                    // Without an answer it may have been done, and the conversation says so once the computer is back.
                    Uncleared.Failed.takeIf { refused.why == Refusal.Refused }
                }
            asked = asked.copy(clearing = false, uncleared = failed)
        }
    }

    fun unclearedRead() {
        asked = asked.copy(uncleared = null)
    }

    fun uncompactedRead() {
        asked = asked.copy(uncompacted = null)
    }

    fun size(tokens: Long) {
        asked = asked.copy(unset = false)
        app.scope.launch { asked = asked.copy(unset = refused { app.cores.setContextSize(ref, tokens) }) }
    }

    /** What comes of it is told with the conversation. */
    fun cache(act: Cache.Act) {
        asked = asked.copy(unkept = false)
        app.scope.launch { asked = asked.copy(unkept = refused { app.cores.setCacheKeep(ref, act == Cache.Act.Resume) }) }
    }

    private suspend fun refused(call: suspend () -> Unit): Boolean = try {
        call()
        false
    } catch (_: RefusedException) {
        true
    }
}

/** What a person does with the goal of [ref]. How it stands then comes with the conversation. */
@Stable
private class Aims(private val app: CoyApp, private val ref: SessionRef) {
    var refused by mutableStateOf(false)
        private set

    fun set(words: String, minutes: Int?) = ask { app.cores.setGoal(ref, words, minutes) }

    fun act(act: GoalAct) = ask { app.cores.controlGoal(ref, act) }

    private fun ask(call: suspend () -> Unit) {
        refused = false
        app.scope.launch {
            try {
                call()
            } catch (_: RefusedException) {
                refused = true
            }
        }
    }
}

/** Has the computer repair a damaged conversation, or copy one that cannot be repaired, and knows how that goes. */
@Stable
private class Mend(private val app: CoyApp, private val ref: SessionRef, private val open: (SessionRef) -> Unit) {
    var stands by mutableStateOf<Mending?>(null)
        private set

    val actions = DamageActions(repair = { work { app.cores.repair(ref) } }, goOnInCopy = { work { open(app.cores.copyWhole(ref)) } })

    /** Whether it is damaged is the computer's word. A later damage has nothing of the last repair. */
    fun of(damage: Damage?) {
        if (damage == null && stands != Mending.UnderWay) stands = null
    }

    private fun work(call: suspend () -> Unit) {
        if (stands == Mending.UnderWay) return
        stands = Mending.UnderWay
        app.scope.launch {
            stands =
                try {
                    call()
                    Mending.Done
                } catch (_: RefusedException) {
                    Mending.Failed
                }
        }
    }
}

/** Where tasks are looked for, at all computers that are there. */
@Composable
internal fun FindRoute(app: CoyApp, places: Places) {
    val computers by app.cores.computers.collectAsStateWithLifecycle()
    val found by app.finder.all.collectAsStateWithLifecycle()
    val visit = rememberSaveable { randomId() }
    LaunchedEffect(visit) { app.finder.open(visit) }
    val field = rememberTextFieldState()
    val open = { ref: SessionRef -> places.go(Place.Talk(ref)) }
    val actions =
        remember(app, places) {
            FindActions(
                back = places::back,
                list = app.finder::list,
                ask = app.finder::ask,
                forget = app.finder::forget,
                more = app.finder::more,
                open = open,
                openArchived = { app.finder.back(it) { open(it) } },
                bringBack = { app.finder.back(it) },
            )
        }
    FindScreen(field, computers, found, actions)
}

/** Ends runs of ultracode, and knows how that goes. */
@Stable
private class RunEnds(private val app: CoyApp, private val ref: SessionRef) {
    var asked by mutableStateOf(RunsAsked())
        private set

    fun stop(run: String) {
        if (run in asked.stopping) return
        asked = RunsAsked(asked.stopping + run)
        app.scope.launch {
            try {
                // It leaves the conversation once the computer has ended it, and stands there as ending until then.
                app.cores.stopRun(ref, run)
            } catch (_: RefusedException) {
                asked = RunsAsked(asked.stopping - run, refused = run)
            }
        }
    }
}

/** Tells the computer which model a conversation goes on with, and knows how that goes. */
@Stable
private class ModelChange(private val app: CoyApp, private val ref: SessionRef) {
    var going by mutableStateOf(false)
        private set
    var refused by mutableStateOf(false)
        private set

    /** What the person has switched ultracode to, until the computer says how it stands. */
    var ultracode by mutableStateOf<Boolean?>(null)
        private set

    fun ultracode(on: Boolean) {
        ultracode = on
        refused = false
        app.scope.launch {
            try {
                app.cores.setUltracode(ref, on)
            } catch (_: RefusedException) {
                refused = true
                ultracode = null
            }
        }
    }

    fun switched() {
        ultracode = null
    }

    fun look() {
        refused = false
        app.models.look(ref.computer)
    }

    fun to(choice: ModelChoice, done: () -> Unit) {
        if (going) return
        going = true
        refused = false
        app.scope.launch {
            try {
                app.cores.setModel(ref, choice)
                done()
            } catch (_: RefusedException) {
                refused = true
            }
            going = false
        }
    }
}

/** Has a stopped conversation go on, and knows how that goes. */
@Stable
private class GoingOn(private val app: CoyApp, private val ref: SessionRef) {
    var asked by mutableStateOf(WaysAsked())
        private set

    /** Something works again. Should the same end be the last one once more, it can be asked for again. */
    fun works() {
        asked = asked.copy(pressed = null, refused = null)
    }

    fun look() = app.asking { app.cores.lookForWays(ref) }

    fun models() {
        asked = asked.copy(models = ModelsRead.Reading)
        app.scope.launch {
            val models =
                try {
                    ModelsRead.Known(app.cores.modelsToGoOn(ref))
                } catch (_: RefusedException) {
                    ModelsRead.Failed
                }
            asked = asked.copy(models = models)
        }
    }

    fun take(turn: String, way: WayOn) = when (way) {
        is WayOn.WhenReset -> press(turn, once = false) { app.cores.goOnLater(ref) }
        WayOn.Now, WayOn.Again -> press(turn) { app.cores.goOn(ref, turn) }
        WayOn.OtherModel -> models()
    }

    fun goOnIn(turn: String, provider: String, model: String) = press(turn) { app.cores.goOnIn(ref, turn, provider, model) }

    /** [once]: the computer takes the turn once and says a moment later that it goes on, so what has gone stays pressed. */
    private fun press(turn: String, once: Boolean = true, call: suspend () -> NoWay?) {
        if (asked.pressed == turn) return
        asked = asked.copy(pressed = turn, refused = null)
        app.scope.launch {
            var went = false
            val why =
                try {
                    call().also { went = it == null }
                } catch (lost: RefusedException) {
                    // That the computer is away stands at the top.
                    NoWay.NothingWent.takeIf { lost.why == Refusal.Refused }
                }
            val over = asked.pressed == turn && !(went && once)
            asked = asked.copy(pressed = asked.pressed.takeIf { !over }, refused = why?.let { turn to it })
        }
    }

    fun stopWaiting() {
        if (asked.cancelling) return
        asked = asked.copy(cancelling = true, notCancelled = false)
        app.scope.launch {
            val refused =
                try {
                    app.cores.stopWaiting(ref)
                    false
                } catch (lost: RefusedException) {
                    lost.why == Refusal.Refused
                }
            asked = asked.copy(cancelling = false, notCancelled = refused)
        }
    }
}

/** What a conversation is called. */
internal fun Resources.titleOf(conversation: Conversation?, session: Session?): String =
    conversation?.about?.title?.ifEmpty { null } ?: session?.title?.ifEmpty { null }?.lineSequence()?.first() ?: text(R.string.new_task)

/** What waits for the person in the conversation [ref], the oldest first. */
internal fun Computer?.asksOf(ref: SessionRef, session: Session?, fates: Map<RequestRef, Fate>): List<Ask> =
    this?.answerable.orEmpty().filter { it.session == ref }.map { Ask(it, session, fates[it.ref]) }

@Composable
internal fun TalkRoute(app: CoyApp, places: Places, ref: SessionRef, back: Boolean) {
    DisposableEffect(ref) {
        app.cores.follow(ref)
        app.lastTalks.seen(ref)
        onDispose {
            app.cores.leave(ref)
            app.lastTalks.seen(ref)
        }
    }
    // A long conversation takes longer to read than a frame lasts. The cells of what did not change are kept.
    val read =
        remember(ref) {
            val cells = Cells()
            app.cores.conversation(ref).map { it to cells.of(it) }.flowOn(Dispatchers.Default)
        }
    val shown by read.collectAsStateWithLifecycle(null)
    val computers by app.cores.computers.collectAsStateWithLifecycle()
    val fates by app.cores.fates.collectAsStateWithLifecycle()
    val outgoing by app.outbox.all.collectAsStateWithLifecycle()
    val conversation = shown?.first
    val look = remember(ref) { UsageLook(app, ref) }
    val going = remember(ref) { GoingOn(app, ref) }
    val change = remember(ref) { ModelChange(app, ref) }
    val ends = remember(ref) { RunEnds(app, ref) }
    val returning = remember(ref) { Returning(app, ref) { places.go(Place.Talk(it)) } }
    val aims = remember(ref) { Aims(app, ref) }
    val mend = remember(ref) { Mend(app, ref) { places.go(Place.Talk(it)) } }
    val damage = conversation?.about?.damage
    LaunchedEffect(ref, damage, mend.stands) { mend.of(damage) }
    LaunchedEffect(ref, conversation?.about?.ultracode) { change.switched() }
    val models by app.models.all.collectAsStateWithLifecycle()
    // A turn uses something up, and whoever sent it may want to know before the next. The library asks at most every two minutes.
    var worked by remember(ref) { mutableStateOf(false) }
    val works = conversation?.about?.working
    LaunchedEffect(ref, works) {
        if (works == false && worked) look.ask(anew = false)
        if (works == true) going.works()
        worked = works == true
    }
    // Which models have something left is not read before a conversation needs another one.
    val stopped = conversation?.about?.ways?.turn
    LaunchedEffect(ref, stopped) { if (stopped != null) going.look() }
    val openings = rememberOpenings()
    LaunchedEffect(conversation) { conversation?.let(app.outbox::saw) }
    val computer = computers.find { it.id == ref.computer }
    // What the model is called stands beside the field.
    LaunchedEffect(ref, computer?.there) { if (computer?.there == true && models[ref.computer]?.models !is ModelsRead.Known) app.models.look(ref.computer) }
    val session = computer?.sessions?.find { it.ref == ref }
    // How far each file is changes a few times a second. A conversation is drawn anew only for those that it speaks of.
    val spoken by remember(ref) { app.spokenOf(ref) }.collectAsStateWithLifecycle(SpokenFiles())
    val resources = LocalResources.current
    val field = remember(ref) { app.drafts.message(ref) }
    var unasked by rememberUnasked(field)
    val talk =
        Talk(
            title = resources.titleOf(conversation, session),
            computer = computer,
            folder = session?.folder,
            several = computers.size > 1,
            conversation = conversation,
            cells = shown?.second.orEmpty(),
            outgoing = remember(outgoing, conversation) { conversation?.let { unseen(outgoing, it) }.orEmpty() },
            metered = spoken.metered,
            pieces = spoken.pieces,
            states = spoken.states,
            sent = spoken.sent,
            trouble = openings.trouble,
            usage =
                look.asked.copy(
                    compacts = session != null && computer.there,
                    compacting = look.asked.compacting || conversation?.about?.doing?.what == Work.Compacting,
                ),
            ways = going.asked,
            model =
                ModelField(
                    models[ref.computer]?.models ?: ModelsRead.Reading,
                    conversation?.about?.model,
                    going = change.going,
                    refused = change.refused,
                    ultracode = conversation?.about?.ultracode?.let { change.ultracode ?: it },
                ),
            runs = ends.asked,
            listed = session != null,
            returns = returning.asked,
            undo = returning.pending(conversation?.about?.undo),
            goalRefused = aims.refused,
            mending = mend.stands,
            side = computer?.sideChat == true && conversation?.state != Reading.Gone,
            unasked = unasked.takeUnless { it == Unasked.Files && spoken.pieces.isEmpty() },
            hooks = rememberHookAsk(app, computer, remember(ref) { Here.InSession(ref.session) }),
            asks = remember(computer?.answerable, fates) { computer.asksOf(ref, session, fates) },
        )
    val slot = remember(ref) { Slot.Talk(ref) }
    val adding = rememberAdding(app, slot, spoken.metered)
    val names = rememberNames(app, ref.computer, Here.InSession(ref.session), project = session?.folder != null)
    val actions =
        remember(app, places, ref, back, openings, look, going, change, ends, adding, names) {
            TalkActions(
                back = places::back.takeIf { back },
                send = {
                    val question = besideIn(field.text)
                    if (question == null) {
                        app.outbox.send(ref, field.take().trim(), app.attaching.take(slot))
                    } else {
                        // What cannot go there stays in the field.
                        unasked =
                            when {
                                app.cores.computers.value.any { it.id == ref.computer && !it.sideChat } -> Unasked.OldComputer
                                question.isNotEmpty() && !app.attaching.all.value[slot].isNullOrEmpty() -> Unasked.Files
                                else -> null
                            }
                        if (unasked == null) {
                            field.clearText()
                            // It is on its way then, whatever becomes of the page.
                            if (question.isNotEmpty()) app.cores.askBeside(ref, question)
                            places.go(Place.Side(ref))
                        }
                    }
                },
                stop = { app.asking { app.cores.stop(ref)?.let(field::giveBack) } },
                decide = { request, decision -> app.cores.decide(request, decision) },
                request = { places.go(Place.Asked(it)) },
                open = { places.go(Place.Talk(it)) },
                again = app.outbox::again,
                takeBack = { id -> app.outbox.takeBack(id) { files -> app.attaching.giveBack(slot, files) }?.let(field::giveBack) },
                openAgain = { app.cores.openAgain(ref) },
                readOlder = { app.cores.readOlder(ref) },
                add = adding,
                names = names,
                dropPiece = { app.attaching.drop(slot, it) },
                files = { places.go(Place.Files(ref.computer)) },
                withoutFiles = { id ->
                    val all = app.porter.passing.value
                    app.outbox.withoutFiles(id) { it.inside == null && it.state(all.files[ref.computer], all.ready.keys) is PieceState.Lost }
                },
                sent = fileActions(app, openings),
                usage =
                    UsageActions(
                        look = {
                            look.ask(anew = false)
                            look.sizes()
                        },
                        ask = { look.ask(anew = true) },
                        size = look::size,
                        cache = look::cache,
                        compact = look::compact,
                        uncompactedRead = look::uncompactedRead,
                        clear = look::clear,
                        unclearedRead = look::unclearedRead,
                    ),
                ways = WaysActions(going::take, going::models, going::goOnIn, going::stopWaiting),
                // A conversation has a model: there is none to leave to the computer.
                model = ModelActions(change::look, { choice, done -> if (choice != null) change.to(choice, done) }, change::ultracode),
                stopRun = ends::stop,
                archive = {
                    places.home()
                    app.putAway.archive(ref, it)
                },
                rename = { app.asking { app.cores.rename(ref, it) } },
                goal = GoalActions(aims::act, aims::set, goOn = { app.outbox.send(ref, it, emptyList()) }),
                returns = returning.actions,
                damage = mend.actions,
                side = { places.go(Place.Side(ref)) },
                changes = { places.go(Place.Changes(if (it == null) ChangesOf.AProject(ref) else ChangesOf.ATurn(ref, it))) },
                fresh = places::home,
                find = { places.go(Place.Find) },
                page = { places.go(Place.Config(ref.computer, it)) },
                hooks = { places.go(Place.Hooks(ref.computer)) },
            )
        }
    ConversationScreen(talk, field, actions)
}

/** A task that has no session yet. Its message stands where it will stand, so the screen does not change when the session comes. */
@Composable
internal fun StartingRoute(app: CoyApp, places: Places, id: String, next: NextTask, back: Boolean) {
    val outgoing by app.outbox.all.collectAsStateWithLifecycle()
    val computers by app.cores.computers.collectAsStateWithLifecycle()
    val task = outgoing.find { it.id == id }
    if (task == null) {
        // It was taken back, or is from before the app was ended and has started since.
        LaunchedEffect(id) { places.drop(Place.Starting(id)) }
        return
    }
    val talk =
        Talk(
            title = task.title(),
            computer = computers.find { it.id == task.computer },
            folder = task.folder,
            several = computers.size > 1,
            conversation = null,
            cells = emptyList(),
            outgoing = listOf(task).filter { it.state != Outgoing.State.Arrived || it.session != null },
        )
    val actions =
        TalkActions(
            back = places::back.takeIf { back },
            again = app.outbox::again,
            takeBack = {
                app.outbox.takeBack(it) { files -> app.attaching.giveBack(Slot.Task, files) }?.let { text ->
                    app.drafts.task().giveBack(text)
                    next.starts(task.computer, task.folder)
                    next.ultracode = task.ultracode
                    places.home()
                    next.keys.want()
                }
            },
        )
    ConversationScreen(talk, null, actions)
}

/** How long the answer stays in sight before the screen goes back to where the person came from. */
private const val ANSWER_SEEN_MS = 700L

@Composable
internal fun AskedRoute(app: CoyApp, places: Places, ref: RequestRef) {
    val computers by app.cores.computers.collectAsStateWithLifecycle()
    val fates by app.cores.fates.collectAsStateWithLifecycle()
    val computer = computers.find { it.id == ref.computer }
    val request = computer?.answerable?.find { it.ref == ref }
    // What was asked stays to be read when it is settled elsewhere while somebody looks at it.
    var last by remember { mutableStateOf<Ask?>(null) }
    val ask = request?.let { Ask(it, computer.sessions.find { session -> session.ref == it.session }, fates[ref]) }
    if (ask != null && ask != last) last = ask
    val shown = ask ?: last
    if (shown == null) {
        // A notification may lead here before the computer has told what waits there.
        if (computer != null && computer.link !is Link.Ended && !(computer.there && computer.known)) {
            RequestAwaited(computer, places::back)
        } else {
            LaunchedEffect(ref) { places.drop(Place.Asked(ref)) }
        }
        return
    }
    var rules by remember(ref) { mutableStateOf(emptyList<String>()) }
    LaunchedEffect(ref, computer?.there) {
        if (rules.isNotEmpty() || computer?.there != true || shown.request.asks !is Asks.Leave) return@LaunchedEffect
        try {
            rules = app.cores.rulesFor(ref)
        } catch (_: RefusedException) {
            // The request can be answered without them.
        }
    }
    val mine = shown.fate is Fate.Taken || (request == null && shown.fate is Fate.Going)
    LaunchedEffect(mine) {
        if (mine) {
            delay(ANSWER_SEEN_MS)
            places.drop(Place.Asked(ref))
        }
    }
    val actions =
        remember(app, places, ref) {
            RequestActions(
                back = places::back,
                decide = { app.cores.decide(ref, it) },
                // The conversation is where most requests are opened from: then it lies below.
                open = { places.backTo(Place.Talk(it)) },
                words = { app.drafts.answer(ref, it) },
            )
        }
    Links(app, places, shown.request.session) { RequestScreen(shown, open = request != null || mine, computer, actions, rules = rules) }
}
