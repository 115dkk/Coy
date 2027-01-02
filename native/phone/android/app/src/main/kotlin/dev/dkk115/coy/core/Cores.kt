package dev.dkk115.coy.core

import dev.dkk115.coy.model.About
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.ComputerUpdate
import dev.dkk115.coy.model.Content
import dev.dkk115.coy.model.Conversation
import dev.dkk115.coy.model.Decision
import dev.dkk115.coy.model.End
import dev.dkk115.coy.model.Fate
import dev.dkk115.coy.model.FileRef
import dev.dkk115.coy.model.FolderException
import dev.dkk115.coy.model.FolderTrouble
import dev.dkk115.coy.model.FolderView
import dev.dkk115.coy.model.FoundTask
import dev.dkk115.coy.model.Leave
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.ModelChoice
import dev.dkk115.coy.model.ModelGroup
import dev.dkk115.coy.model.NoWay
import dev.dkk115.coy.model.PageException
import dev.dkk115.coy.model.PageTrouble
import dev.dkk115.coy.model.Parcel
import dev.dkk115.coy.model.Parcels
import dev.dkk115.coy.model.Reading
import dev.dkk115.coy.model.RequestRef
import dev.dkk115.coy.model.SeenException
import dev.dkk115.coy.model.SeenTrouble
import dev.dkk115.coy.model.Session
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.SettingsAnswer
import dev.dkk115.coy.model.Shelf
import dev.dkk115.coy.model.SideChat
import dev.dkk115.coy.model.SideRefused
import dev.dkk115.coy.model.StartContext
import dev.dkk115.coy.model.Trouble
import dev.dkk115.coy.model.Uncompacted
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.util.concurrent.ConcurrentHashMap
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import dev.dkk115.coy.model.Back as ModelBack
import dev.dkk115.coy.model.Branch as ModelBranch
import dev.dkk115.coy.model.Change as ModelChange
import dev.dkk115.coy.model.ChangesOf as ModelChangesOf
import dev.dkk115.coy.model.FolderAnswer as ModelFolderAnswer
import dev.dkk115.coy.model.FolderPlace as ModelFolderPlace
import dev.dkk115.coy.model.GoalAct as ModelGoalAct
import dev.dkk115.coy.model.GoingBack as ModelGoingBack
import dev.dkk115.coy.model.Here as ModelHere
import dev.dkk115.coy.model.HookFailure as ModelHookFailure
import dev.dkk115.coy.model.HookTarget as ModelHookTarget
import dev.dkk115.coy.model.HookView as ModelHookView
import dev.dkk115.coy.model.ProjectChanges as ModelProjectChanges
import dev.dkk115.coy.model.SeenFile as ModelSeenFile
import dev.dkk115.coy.model.SeenPage as ModelSeenPage
import dev.dkk115.coy.model.SeenPicture as ModelSeenPicture
import dev.dkk115.coy.model.SeenText as ModelSeenText
import dev.dkk115.coy.model.SettingChange as Change
import dev.dkk115.coy.model.SideTrouble as ModelSideTrouble
import dev.dkk115.coy.model.SideWhy as ModelSideWhy
import dev.dkk115.coy.model.SkillName as ModelSkillName
import dev.dkk115.coy.model.UndoTold as ModelUndoTold
import dev.dkk115.coy.model.WentBack as ModelWentBack

/** A folder on a computer that tasks are started in. */
data class Folder(val path: String, val name: String)

/** Why something that was asked of a computer did not happen. */
enum class Refusal {
    /** The connection ended meanwhile, and nothing has happened there. */
    Lost,

    /** This computer is not connected to any more. */
    Closed,

    /** Nobody can tell whether it arrived. */
    Unsure,

    /** The computer said no. */
    Refused,
}

data class RefusedFile(val name: String, val why: FileRefusal)

class RefusedException(val why: Refusal, message: String?, val file: RefusedFile? = null) : Exception(message)

/** What a person does to a file. */
enum class FileAct { Accept, Refuse, Pause, Resume, Cancel }

/** How a connection is made: it tells its news to the observer it is given. */
typealias Way = suspend (PhoneObserver) -> CoreConnectionInterface

/**
 * Owns the connections to all computers. Everything that they tell ends up in [computers] and in the [conversation]s as plain state that
 * nobody changes any more, and everything that a person does goes through here.
 *
 * The news come on a thread of each connection's own. What a person does, and [scope], are on the main thread. Both only ever replace
 * whole values.
 *
 * [note] is given what the core said when something did not happen, in its own words: for the log, since no screen shows them.
 * [mayUseNetwork]: whether the phone lets the app speak to the computers of its own network. [desk]: where files are kept, once that is ready;
 * null when there can be none.
 */
class Cores(
    private val scope: CoroutineScope,
    private val note: (String) -> Unit = {},
    private val mayUseNetwork: () -> Boolean = { true },
    private val desk: Deferred<FileDesk?>? = null,
    /** Where the disk is read. */
    private val disk: CoroutineDispatcher = Dispatchers.IO,
    private val now: () -> Long = System::currentTimeMillis,
) {
    /** [local]: it is reached over the phone's own network. */
    private class Held(var way: Way, val local: Boolean) {
        /** Counts the connections made. News of an older one say nothing any more. */
        @Volatile var generation = 0

        /** Null until it is made. It may have told that it stands before that. */
        val made = MutableStateFlow<CoreConnectionInterface?>(null)
        val connection: CoreConnectionInterface? get() = made.value

        /** When its lists last had to be read anew, because they would have been wrong. */
        val broken = ArrayDeque<Long>()

        /** The version of Coy there that turned out to have no side chats. Another one may have them. */
        @Volatile var withoutSideChat: String? = null

        @Volatile var withoutHooks: String? = null

        val files = MutableStateFlow<Files>(Files.Opening)

        /** The files are being opened. Whoever does not want them any more takes this away, and they are closed as soon as they are there. */
        var opening: Job? = null

        /** The files of the connection before this one are being closed: two at a time would write the same notes. */
        var closing: Job? = null

        @Volatile lateinit var mirror: Mirror
    }

    private sealed interface Files {
        data object Opening : Files

        data class Open(val files: CoreFilesInterface) : Files

        /** This way to a computer has none. */
        data object None : Files
    }

    private class Followed(val state: MutableStateFlow<Conversation>, var followers: Int = 0, var leaving: Job? = null) {
        @Volatile var opened = false
        val side = MutableStateFlow(SideChat())
        var watching = 0
        var subscribed = false
    }

    private class HookWatch(val state: MutableStateFlow<ModelHookView>, var viewers: Int = 0)

    private val hookWatches = ConcurrentHashMap<Pair<String, HookTarget>, HookWatch>()
    private val held = LinkedHashMap<String, Held>()
    private val followed = ConcurrentHashMap<SessionRef, Followed>()

    private val shown = MutableStateFlow<List<Computer>>(emptyList())
    val computers: StateFlow<List<Computer>> = shown.asStateFlow()

    private val decided = MutableStateFlow<Map<RequestRef, Fate>>(emptyMap())

    /** What has become of the decisions made here, for as long as the requests are there. */
    val fates: StateFlow<Map<RequestRef, Fate>> = decided.asStateFlow()

    private val passing = MutableStateFlow<Map<String, Parcels>>(emptyMap())

    /** The files of each computer, by its id. They change a few times a second while one moves, and nothing else does with them. */
    val files: StateFlow<Map<String, Parcels>> = passing.asStateFlow()

    /** When the decisions that are still on their way were made. */
    private val decidedAt = ConcurrentHashMap<RequestRef, Long>()

    /** Whether a decision of the last [ms] has not arrived yet. */
    fun isDeciding(ms: Long): Boolean = decided.value.any { (ref, fate) -> fate is Fate.Going && now() - (decidedAt[ref] ?: 0) < ms }

    /** Told of a message that comes back because another device stopped its turn before anything came of it. Set it before [add]. */
    var onGivenBack: (SessionRef, String) -> Unit = { _, _ -> }

    /** Returns a question once, whether or not anybody still looks at the chat. */
    var onSideRefused: (SessionRef, String) -> Unit = { _, _ -> }

    /** Shows what an earlier run of the app knew of a computer. The way to it comes with [add]. */
    fun expect(computer: Computer) = shown.update { all ->
        if (all.any { it.id == computer.id }) all else all + computer.copy(link = Link.Connecting(), known = false)
    }

    /**
     * Knows a computer from now on and stays connected to it. [lastThere]: when it was last seen, by an earlier run of the app. [anew]: the
     * phone was connected with it once more, so there is another way to one that may be known already.
     */
    fun add(id: String, name: String, lastThere: Long? = null, local: Boolean = false, anew: Boolean = false, way: Way) {
        val one =
            synchronized(held) {
                val there = held[id]
                if (there != null && !anew) return
                there?.also { it.way = way } ?: Held(way, local).also { held[id] = it }
            }
        shown.update { all -> if (all.any { it.id == id }) all else all + Computer(id, name, lastThere = lastThere) }
        change(id) { copy(name = name, lastThere = listOfNotNull(this.lastThere, lastThere).maxOrNull()) }
        one.broken.clear()
        connect(id, one)
    }

    /** It is shown from memory alone: nobody has said how it is reached. */
    fun isExpected(id: String): Boolean = synchronized(held) { id !in held }

    fun rename(id: String, name: String) = change(id) { copy(name = name) }

    /** Forgets a computer and everything that it told. */
    fun remove(id: String) {
        val gone = synchronized(held) { held.remove(id) }
        gone?.let { it.generation++ }
        shown.update { all -> all.filter { it.id != id } }
        decided.update { all -> all.filterKeys { it.computer != id } }
        passing.update { it - id }
        followed.keys.filter { it.computer == id }.forEach { followed.remove(it) }
        hookWatches.keys.filter { it.first == id }.forEach { hookWatches.remove(it) }
        gone?.let(::closeFiles)
        gone?.connection?.let { end(it) }
    }

    /** Waits until nothing writes the files of a computer that was [remove]d, and forgets what was kept of them under [association]. */
    suspend fun forgetFiles(association: String, closing: Job?) {
        closing?.join()
        try {
            desk?.await()?.forget(association)
        } catch (failure: PhoneFailure) {
            note("files are left: $failure")
        }
    }

    /** What still has to end before the files of a computer can be forgotten. To be asked for before it is [remove]d. */
    fun closingFiles(id: String): Job? {
        val one = synchronized(held) { held[id] } ?: return null
        closeFiles(one)
        return one.closing
    }

    /** The app is in front again: whoever waits for the next try makes it now. */
    fun wake() {
        connections().forEach { it.wake() }
        shown.value.filter { (it.link as? Link.Ended)?.why == End.KeyBusy }.forEach { again(it.id) }
        synchronized(held) { held.toMap() }.forEach { (id, one) -> change(id) { copy(link = one.seen(link)) } }
    }

    /** A connection that the phone does not let through looks like a computer that is switched off. Here the person hears which it is. */
    private fun Held.seen(link: Link): Link {
        val hindered = local && !mayUseNetwork()
        return when (link) {
            is Link.Connecting -> link.copy(trouble = link.trouble.unless(hindered))
            is Link.Reconnecting -> link.copy(trouble = link.trouble.unless(hindered))
            is Link.Online, is Link.Ended -> link
        }
    }

    private fun Trouble?.unless(hindered: Boolean) = when {
        this == Trouble.NoNetwork -> this
        hindered -> Trouble.LocalNetwork
        else -> takeIf { it != Trouble.LocalNetwork }
    }

    /** The phone has another network, or has one again. */
    fun networkChanged() = connections().forEach { it.networkChanged() }

    /** The networks that the phone makes now. The computers are looked for in them. */
    fun ownNetworks(now: List<OwnNetwork>) {
        own = now
        connections().forEach { it.setOwnNetworks(now) }
    }

    private var own = emptyList<OwnNetwork>()

    /** Connects again to a computer that is not tried any more. */
    fun again(id: String) {
        val one = synchronized(held) { held[id] } ?: return
        if (shown.value.find { it.id == id }?.link !is Link.Ended) return
        one.broken.clear()
        connect(id, one)
    }

    private fun connections() = synchronized(held) { held.values.mapNotNull { it.connection } }

    private fun connect(id: String, one: Held) {
        val generation = ++one.generation
        val mirror = Mirror(id)
        one.mirror = mirror
        val before = one.connection
        one.made.value = null
        closeFiles(one)
        change(id) { copy(link = one.seen(Link.Connecting())) }
        // What is followed is told anew by the new connection.
        val open = followed.filterKeys { it.computer == id }
        open.values.forEach {
            it.opened = false
            it.subscribed = false
        }
        scope.launch {
            before?.let { end(it) }
            val told = Told(id, one, mirror, generation)
            val connection =
                try {
                    one.way(told)
                } catch (stopped: CancellationException) {
                    throw stopped
                } catch (failure: Exception) {
                    note("no connection: $failure")
                    if (one.generation == generation) change(id) { copy(link = Link.Ended(failure.toEnd())) }
                    return@launch
                }
            if (one.generation != generation) return@launch end(connection)
            if (own.isNotEmpty()) connection.setOwnNetworks(own)
            one.made.value = connection
            hookWatches.forEach { (key, watch) ->
                if (key.first == id && watch.viewers > 0) connection.watchHooks(key.second)
            }
            followed.keys.filter { it.computer == id }.forEach { open(it) }
            openFiles(id, one, connection, generation)
        }
    }

    // The files.

    private fun openFiles(id: String, one: Held, connection: CoreConnectionInterface, generation: Int) {
        val before = one.closing
        val opening =
            scope.launch(start = CoroutineStart.LAZY) {
                val mine = coroutineContext.job
                before?.join()
                val desk = desk?.await()
                if (one.opening != mine) return@launch
                // The notes of every file that ever passed are read here. That may take a while, and the screen goes on meanwhile.
                val files =
                    try {
                        desk?.let { withContext(disk) { connection.files(it, ToldOfFiles(id, one, connection, generation)) } }
                    } catch (failure: PhoneFailure) {
                        note("no files: $failure")
                        null
                    } catch (stopped: CancellationException) {
                        throw stopped
                    } catch (_: IllegalStateException) {
                        // The connection was let go of before this came to it.
                        null
                    }
                if (one.opening != mine) {
                    files?.let { end(it) }
                    return@launch
                }
                one.opening = null
                one.files.value = if (files == null) Files.None else Files.Open(files)
                // Whoever waits for one hears that there are none.
                if (files == null) passing.update { it + (id to Parcels(known = true)) }
            }
        one.opening = opening
        opening.start()
    }

    private fun closeFiles(one: Held) {
        val files = (one.files.value as? Files.Open)?.files
        val opening = one.opening
        one.opening = null
        one.files.value = Files.Opening
        if (files == null && opening == null) return
        one.closing =
            scope.launch {
                opening?.join()
                files?.let { end(it) }
            }
    }

    private suspend fun end(files: CoreFilesInterface) {
        try {
            files.stop()
        } catch (_: PhoneFailure) {
            // Whatever it held, the next one reads from the disk.
        }
        (files as? AutoCloseable)?.close()
    }

    /** Takes the news of the files in. They come on a thread of their own. */
    private inner class ToldOfFiles(val id: String, val one: Held, val connection: CoreConnectionInterface, val generation: Int) : FilesObserver {
        private var files: List<Parcel> = emptyList()

        /** What there was when the core last said so, over the connection before this one at first. */
        private var before = passing.value[id]?.all.orEmpty()

        override fun updated(edits: List<FileEdit>, known: Boolean) {
            if (one.generation != generation) return
            try {
                val next = ArrayList(files)
                for (edit in edits) {
                    when (edit) {
                        is FileEdit.Splice -> next.splice(edit.at.place(), edit.remove.place(), edit.insert.map { it.toModel(id) })
                        is FileEdit.Replace -> next.replace(edit.at.place(), edit.item.toModel(id)) { it.ref.id }
                    }
                }
                files = next.onlyOnce { it.ref.id }
                // Until the core has told what there is, what was seen before is seen still, beside what is sent meanwhile.
                if (known) before = files
                val seen = if (known) files else (files + before).distinctBy { it.ref.id }
                passing.update { it + (id to Parcels(seen, known)) }
            } catch (failure: WrongList) {
                note("the files could not be taken in: $failure")
                scope.launch {
                    if (one.generation != generation) return@launch
                    closeFiles(one)
                    openFiles(id, one, connection, generation)
                }
                throw ObserverFailure.Failed(failure.message.orEmpty())
            }
        }
    }

    /** The files of a computer, once they can be spoken of; null when there are none. */
    private suspend fun filesOf(computer: String): CoreFilesInterface? {
        val one = synchronized(held) { held[computer] } ?: return null
        val (files, link) =
            combine(one.files, shown) { files, all -> files to all.find { it.id == computer }?.link }
                .first { (files, link) -> files != Files.Opening || link == null || link is Link.Ended }
        // Behind a connection that has ended nothing goes on, and nothing more is told.
        return (files as? Files.Open)?.files.takeIf { link != null && link !is Link.Ended }
    }

    /** Comes back once what is done to files of this computer is taken down at once, or when there are none. */
    suspend fun filesOpen(computer: String) {
        filesOf(computer)
    }

    /**
     * Sends files that the app can read by [NewFile.source]. They are in [files] when this comes back, and go when the computer is there. False
     * when there is no way to send any.
     */
    suspend fun sendFiles(computer: String, files: List<NewFile>): Boolean = try {
        filesOf(computer)?.send(files) != null
    } catch (failure: PhoneFailure) {
        note("not sent: $failure")
        false
    }

    /** What a person does to files is seen at once, and the computer hears of it when it is there. */
    fun act(files: List<FileRef>, act: FileAct) {
        files.groupBy { it.computer }.forEach { (computer, refs) ->
            val open = (synchronized(held) { held[computer] }?.files?.value as? Files.Open)?.files
            if (open != null) {
                refs.forEach { open.act(it.id, act) }
            } else {
                // The app was started for the button of a notification.
                scope.launch { filesOf(computer)?.let { files -> refs.forEach { files.act(it.id, act) } } }
            }
        }
    }

    private fun CoreFilesInterface.act(id: String, act: FileAct) = when (act) {
        FileAct.Accept -> accept(id)
        FileAct.Refuse -> refuse(id)
        FileAct.Pause -> pause(id)
        FileAct.Resume -> resume(id)
        FileAct.Cancel -> cancel(id)
    }

    /** What was last said to [letMove]. */
    @Volatile private var leave: Leave? = null

    /** Which files may move from now on. It has to be said before one is accepted that may not move without it. */
    @OptIn(ExperimentalCoroutinesApi::class)
    fun letMove(leave: Leave) {
        this.leave = leave
        val desk = desk ?: return
        // Whoever had to wait for the desk says what holds by then, and not what held before.
        if (desk.isCompleted) heed(desk.getCompleted()) else scope.launch { heed(desk.await()) }
    }

    private fun heed(desk: FileDesk?) = leave?.let { desk?.letMove(it.all, it.these.toList()) }

    private fun end(connection: CoreConnectionInterface) {
        scope.launch {
            try {
                connection.disconnect()
            } catch (_: PhoneFailure) {
                // It is over either way.
            }
            (connection as? AutoCloseable)?.close()
        }
    }

    private fun change(id: String, how: Computer.() -> Computer) = shown.update { all -> all.map { if (it.id == id) it.how() else it } }

    /** Takes the news of one connection in. Throwing from here ends that connection, which is meant when the lists would be wrong. */
    private inner class Told(val id: String, val one: Held, val mirror: Mirror, val generation: Int) : PhoneObserver {
        override fun updated(update: PhoneUpdate) {
            if (one.generation != generation) return
            try {
                take(update)
            } catch (failure: Throwable) {
                // Whatever it was, the library ends the connection for it and says no more, not even that it has ended.
                note("the news could not be taken in: $failure")
                scope.launch { readAnew(id, one, generation) }
                throw ObserverFailure.Failed(failure.message.orEmpty())
            }
        }

        private fun take(update: PhoneUpdate) {
            when (update) {
                is PhoneUpdate.Link -> {
                    mirror.take(update.state)
                    // The library would go on trying, with a key that is not there.
                    if ((mirror.link as? Link.Ended)?.why == End.KeyGone) scope.launch { giveUp(one, generation) }
                    val told = (update.state as? LinkState.Online)?.core?.computerUpdate?.toModel()
                    change(id) {
                        val left = link is Link.Online && mirror.link !is Link.Online
                        copy(
                            link = one.seen(mirror.link),
                            hooks = (mirror.link as? Link.Online)?.let { it.version != one.withoutHooks } ?: hooks,
                            sideChat = (mirror.link as? Link.Online)?.let { it.version != one.withoutSideChat } ?: sideChat,
                            lastThere =
                                if (left) {
                                    now()
                                } else if (mirror.link is Link.Online) {
                                    null
                                } else {
                                    lastThere
                                },
                            // What it said last still stands: the Coy there may be starting again, with the core or before it.
                            update = told ?: this.update,
                            untoldSince = if (told != null || this.update == null) null else untoldSince ?: now(),
                        )
                    }
                }

                is PhoneUpdate.Sessions -> {
                    mirror.take(update)
                    // Until the core has told its list an empty one says nothing, and what was there before stays.
                    if (mirror.known) change(id) { copy(sessions = glimpsed(sessions), known = true, more = mirror.more) }
                }

                is PhoneUpdate.Requests -> {
                    mirror.take(update)
                    val there = mirror.requests.mapTo(HashSet()) { it.ref }
                    decided.update { all -> all.filterKeys { it.computer != id || it in there } }
                    change(id) { copy(requests = mirror.requests) }
                }

                is PhoneUpdate.Conversation -> {
                    converse(update)
                }

                is PhoneUpdate.ConversationEnded -> {
                    mirror.closes(update.session)
                    followed[SessionRef(id, update.session)]?.state?.update { it.copy(state = Reading.Gone) }
                }

                is PhoneUpdate.Hooks -> {
                    val view = update.view.toModel()
                    if (view is ModelHookView.Failed && view.why == ModelHookFailure.OldComputer) {
                        one.withoutHooks = (mirror.link as? Link.Online)?.version
                        change(id) { copy(hooks = false) }
                    }
                    hookWatches[id to update.target]?.state?.value = view
                }

                is PhoneUpdate.SideChat -> {
                    followed[SessionRef(id, update.session)]?.side?.update { update.applyTo(it) }
                    if (!update.info.supported) {
                        one.withoutSideChat = (mirror.link as? Link.Online)?.version
                        change(id) { copy(sideChat = false) }
                    }
                }

                is PhoneUpdate.SideRefused -> {
                    val ref = SessionRef(id, update.session)
                    val refused = SideRefused(update.question, update.trouble.toModel())
                    followed[ref]?.side?.update { it.copy(refused = refused, sending = it.sending.takeIf { sent -> sent != update.question }) }
                    onSideRefused(ref, update.question)
                }

                is PhoneUpdate.GivenBack -> {
                    onGivenBack(SessionRef(id, update.session), update.text)
                }
            }
        }

        private fun converse(update: PhoneUpdate.Conversation) {
            val open = mirror.take(update) ?: return
            val ref = SessionRef(id, update.session)
            followed[ref]?.state?.value = Conversation(ref, open.rows, open.about, Reading.Open)
            // The list of sessions knows less than the conversation: what the agent does now, and what it said last.
            if (update.state != null) change(id) { copy(sessions = glimpsed(sessions)) }
        }

        private fun glimpsed(before: List<Session>): List<Session> {
            val known = before.associateBy { it.ref }
            return mirror.sessions.map { session ->
                val open = followed[session.ref]?.takeIf { it.opened }?.state?.value?.takeIf { it.state == Reading.Open }
                val old = known[session.ref]
                when {
                    open != null -> session.copy(doing = open.about?.doing.takeIf { session.working }, said = lastWords(open).takeIf { !session.working })
                    old != null && old.activeAt == session.activeAt && !session.working -> session.copy(said = old.said)
                    else -> session
                }
            }
        }
    }

    private fun lastWords(conversation: Conversation): String? =
        conversation.rows.asReversed().firstNotNullOfOrNull { row -> (row.content as? Content.Reply)?.text?.takeIf { it.isNotBlank() } }

    /** The lists of a connection would have been wrong, so another one tells them from the beginning. Not for ever: that would help nobody. */
    private fun readAnew(id: String, one: Held, generation: Int) {
        if (one.generation != generation) return
        val time = now()
        one.broken.addLast(time)
        while (time - one.broken.first() > BROKEN_WITHIN.inWholeMilliseconds) one.broken.removeFirst()
        if (one.broken.size > BROKEN_AT_MOST) {
            one.generation++
            closeFiles(one)
            change(id) { copy(link = Link.Ended(End.Failed), lastThere = lastThere ?: time) }
        } else {
            connect(id, one)
        }
    }

    /** Ends a connection that cannot come to stand any more. */
    private fun giveUp(one: Held, generation: Int) {
        if (one.generation != generation) return
        one.generation++
        closeFiles(one)
        val connection = one.connection ?: return
        one.made.value = null
        end(connection)
    }

    /** The connection to a computer, once it is made; it need not stand yet. */
    private suspend fun connection(computer: String): CoreConnectionInterface {
        val one = synchronized(held) { held[computer] } ?: throw RefusedException(Refusal.Closed, null)
        val (made) =
            combine(one.made, shown) { made, all -> made to all.find { it.id == computer }?.link }
                .first { (made, link) -> made != null || link == null || link is Link.Ended }
        return made ?: throw RefusedException(Refusal.Closed, null)
    }

    /** A conversation as it is known now, from the moment somebody [follow]s it. */
    fun conversation(ref: SessionRef): StateFlow<Conversation> = one(ref).state

    private fun one(ref: SessionRef) = followed.getOrPut(ref) { Followed(MutableStateFlow(Conversation(ref))) }

    /** Pair each watch with [unwatchHooks]. A page and several fields may be open at the same time. */
    fun watchHooks(computer: String, target: ModelHookTarget): StateFlow<ModelHookView> {
        val key = computer to target.toCore()
        val empty = target is ModelHookTarget.Card && target.here == ModelHere.NewTask(null)
        val watch = hookWatches.getOrPut(key) { HookWatch(MutableStateFlow(if (empty) ModelHookView.Card(null) else ModelHookView.Reading)) }
        if (++watch.viewers == 1) synchronized(held) { held[computer] }?.connection?.watchHooks(key.second)
        return watch.state
    }

    fun unwatchHooks(computer: String, target: ModelHookTarget) {
        val key = computer to target.toCore()
        val watch = hookWatches[key] ?: return
        if (--watch.viewers > 0) return
        hookWatches.remove(key)
        synchronized(held) { held[computer] }?.connection?.unwatchHooks(key.second)
    }

    fun readHooksAgain(computer: String, target: ModelHookTarget) {
        val key = computer to target.toCore()
        if (key in hookWatches.keys) synchronized(held) { held[computer] }?.connection?.watchHooks(key.second)
    }

    /** Null means taken. A lost answer is never a reason to send the same change again. */
    suspend fun setHook(computer: String, name: String, on: Boolean): ModelHookFailure? = changeHooks(computer) { setHook(name, on) }

    suspend fun setAllHooks(computer: String, on: Boolean): ModelHookFailure? = changeHooks(computer) { setAllHooks(on) }

    suspend fun answerHookFolder(computer: String, path: String, answer: ModelFolderAnswer): ModelHookFailure? =
        changeHooks(computer) { answerHookFolder(path, answer.toCore()) }

    suspend fun markHooksSeen(computer: String, path: String): ModelHookFailure? = changeHooks(computer) { markHooksSeen(path) }

    private suspend fun changeHooks(computer: String, call: suspend CoreConnectionInterface.() -> HookFailure?): ModelHookFailure? {
        val connection = synchronized(held) { held[computer] }?.connection ?: return ModelHookFailure.Away
        return try {
            connection.call()?.toModel()
        } catch (_: PhoneFailure) {
            ModelHookFailure.Unknown
        }
    }

    /** The side chat has its own flow: its answer streams without changing [conversation]. */
    fun sideChat(ref: SessionRef): StateFlow<SideChat> = one(ref).side

    /** Keeps the conversation open for its feed too. Pair each call with [unwatchSideChat]. */
    fun watchSideChat(ref: SessionRef) {
        val it = one(ref)
        if (++it.watching != 1) return
        follow(ref)
        if (it.subscribed) synchronized(held) { held[ref.computer] }?.connection?.watchSideChat(ref.session)
    }

    fun unwatchSideChat(ref: SessionRef) {
        val it = followed[ref] ?: return
        if (it.watching == 0 || --it.watching != 0) return
        if (it.subscribed) synchronized(held) { held[ref.computer] }?.connection?.unwatchSideChat(ref.session)
        leave(ref)
    }

    /** Reads the side chat once more, for whoever could not and still looks. */
    fun readSideChatAgain(ref: SessionRef) {
        val it = followed[ref] ?: return
        if (it.watching > 0 && it.subscribed) synchronized(held) { held[ref.computer] }?.connection?.watchSideChat(ref.session)
    }

    /**
     * Puts a question to the side chat of a conversation that is open here, whether anybody watches the chat yet or not. A refused one goes
     * back to the draft by [onSideRefused], never by the outbox.
     */
    fun askBeside(ref: SessionRef, question: String) {
        val it = one(ref)
        val connection = synchronized(held) { held[ref.computer] }?.connection
        if (connection == null || !it.subscribed) {
            val trouble = ModelSideTrouble(ModelSideWhy.Unreachable)
            it.side.update { chat -> chat.copy(refused = SideRefused(question, trouble)) }
            onSideRefused(ref, question)
            return
        }
        // It stands there at once: a second press asks nothing more.
        it.side.update { chat -> chat.copy(refused = null, sending = question) }
        connection.askBeside(ref.session, question)
    }

    suspend fun stopSideChat(ref: SessionRef): ModelSideTrouble? = asking { connection(ref.computer).stopSideChat(ref.session)?.toModel() }

    suspend fun clearSideChat(ref: SessionRef): ModelSideTrouble? = asking { connection(ref.computer).clearSideChat(ref.session)?.toModel() }

    /** The choice holds for every side chat on this computer. Null leaves it to Coy. */
    suspend fun chooseSideModel(computer: String, choice: ModelChoice?): ModelSideTrouble? =
        asking { connection(computer).chooseSideModel(choice?.toCore())?.toModel() }

    /** Somebody looks at the conversation until they [leave]. */
    fun follow(ref: SessionRef) {
        val it = one(ref)
        it.followers++
        it.leaving?.cancel()
        it.leaving = null
        if (!it.opened) open(ref)
    }

    /**
     * It is followed a little longer: whoever goes back to the list for a moment finds it as they left it, and the core has not to send all
     * of it again.
     */
    fun leave(ref: SessionRef) {
        val it = followed[ref] ?: return
        it.followers = (it.followers - 1).coerceAtLeast(0)
        if (it.followers > 0) return
        it.leaving?.cancel()
        it.leaving =
            scope.launch {
                delay(LINGER)
                it.opened = false
                it.subscribed = false
                synchronized(held) { held[ref.computer] }?.let { one ->
                    one.mirror.closes(ref.session)
                    one.connection?.closeConversation(ref.session)
                }
                // The rows stay, to be read while the conversation is opened the next time.
                it.state.update { conversation -> conversation.copy(state = Reading.Opening) }
            }
    }

    /** Opens a conversation again that could not be opened. */
    fun openAgain(ref: SessionRef) {
        val it = followed[ref] ?: return
        it.opened = false
        open(ref)
    }

    /** Has the messages before the first one read. They come as those that are written do, and the conversation says how that goes. */
    fun readOlder(ref: SessionRef) {
        val connection = synchronized(held) { held[ref.computer] }?.connection ?: return
        scope.launch {
            try {
                connection.readOlder(ref.session)
            } catch (failure: PhoneFailure) {
                note("${failure::class.simpleName}: ${failure.message}")
            }
        }
    }

    private fun open(ref: SessionRef) {
        val it = one(ref)
        val one = synchronized(held) { held[ref.computer] } ?: return
        val connection = one.connection ?: return
        it.opened = true
        it.state.update { conversation -> conversation.copy(state = Reading.Opening) }
        it.subscribed = false
        one.mirror.opens(ref.session)
        scope.launch {
            try {
                connection.openConversation(ref.session)
                if (one.connection === connection && it.opened) {
                    it.subscribed = true
                    if (it.watching > 0) connection.watchSideChat(ref.session)
                }
            } catch (_: PhoneFailure.Closed) {
                // The computer says why it is away.
                it.opened = false
            } catch (failure: PhoneFailure) {
                note("${failure::class.simpleName}: ${failure.message}")
                it.opened = false
                it.state.update { conversation -> conversation.copy(state = Reading.Refused) }
            }
        }
    }

    /**
     * Sends a message under a [name] that the app has made for it. The computer runs one name once: a message that may have arrived can be
     * sent again under the same.
     */
    suspend fun send(ref: SessionRef, name: String, text: String, files: List<PromptFile> = emptyList()) {
        asking { connection(ref.computer).send(ref.session, Message(files = files, name = name, text = text)) }
    }

    /** Stops the running turn. The answer is a message that nothing had come of yet. */
    suspend fun stop(ref: SessionRef): String? = asking { connection(ref.computer).stop(ref.session) }

    /**
     * Asks what is left at the provider that a followed conversation runs on; it comes with what is told [About] it. The library asks the
     * computer at most every two minutes. [anew]: the person wants to know it from the provider, now.
     */
    suspend fun askPlan(ref: SessionRef, anew: Boolean = false) = asking { connection(ref.computer).askPlan(ref.session, anew) }

    /** Reads which sizes the context of a followed conversation can have. They come the same way. */
    suspend fun readSizes(ref: SessionRef) = asking { connection(ref.computer).readSizes(ref.session) }

    /** Has a conversation go on with a context of [tokens] from its next message on. */
    suspend fun setContextSize(ref: SessionRef, tokens: Long) = asking { connection(ref.computer).setContextSize(ref.session, tokens) }

    /** Stops the renewal of the prompt cache in a conversation, or takes it up again while the cache is there. */
    suspend fun setCacheKeep(ref: SessionRef, keep: Boolean) = asking { connection(ref.computer).setCacheKeep(ref.session, keep) }

    /** Has the Coy on [computer] look for a version, take it or restart into it. How far it is comes with the news of that computer. */
    suspend fun updateComputer(computer: String, act: ComputerUpdate.Act) = asking { connection(computer).updateComputer(act.toCore()) }

    /** Reads what decides which ways on a followed conversation has that a limit has stopped. They come with what is told [About] it. */
    suspend fun lookForWays(ref: SessionRef) = asking { connection(ref.computer).lookForWays(ref.session) }

    /** The models that it can go on in. */
    suspend fun modelsToGoOn(ref: SessionRef): List<ModelGroup> = asking { connection(ref.computer).modelsToGoOn(ref.session).map { it.toModel() } }

    /** Has a stopped [turn] go on in the model that the conversation has. The answer is why it does not; null when it does. */
    suspend fun goOn(ref: SessionRef, turn: String): NoWay? = asking { connection(ref.computer).goOn(ref.session, turn)?.toModel() }

    /** Has it go on in another model, which the conversation keeps. */
    suspend fun goOnIn(ref: SessionRef, turn: String, provider: String, model: String): NoWay? =
        asking { connection(ref.computer).goOnIn(ref.session, turn, provider, model)?.toModel() }

    /** Has the computer go on by itself once the limit starts anew. */
    suspend fun goOnLater(ref: SessionRef): NoWay? = asking { connection(ref.computer).goOnLater(ref.session)?.toModel() }

    /** The computer is not to go on by itself. */
    suspend fun stopWaiting(ref: SessionRef) = asking { connection(ref.computer).stopWaiting(ref.session) }

    /** The projects of a computer, the one worked in last first. */
    suspend fun folders(computer: String): List<Folder> = asking { connection(computer).projects().map { Folder(it.path, it.name) } }

    /** Where one can begin to look for a folder of the computer. */
    suspend fun folderPlaces(computer: String): List<ModelFolderPlace> = looking { connection(computer).folderPlaces().map { it.toModel() } }

    /** The folder at [path] and the folders in it; null for the one that the computer begins with. */
    suspend fun lookInto(computer: String, path: String?): FolderView = looking { connection(computer).lookInto(path).toModel() }

    /** Makes the folder [name] in the folder at [parent]. */
    suspend fun makeFolder(computer: String, parent: String, name: String): FolderView = looking { connection(computer).makeFolder(parent, name).toModel() }

    /** Makes the folder a project of the computer, whose files a phone can look through. */
    suspend fun chooseFolder(computer: String, path: String): Folder = looking { connection(computer).chooseFolder(path).let { Folder(it.path, it.name) } }

    /** What a task in [folder] would begin with on [model], and with [ultracode] or without; null where the computer does not reckon it. */
    suspend fun startingContext(computer: String, folder: String?, model: ModelChoice? = null, ultracode: Boolean? = null): StartContext? =
        asking { connection(computer).startingContext(folder, model?.toCore(), ultracode)?.toModel() }

    /** Whether a new task starts with ultracode when nobody says so; null where the computer does not tell. */
    suspend fun newTaskUltracode(computer: String): Boolean? = asking { connection(computer).newTaskUltracode() }

    /** Switches ultracode for the next turn of a conversation. */
    suspend fun setUltracode(ref: SessionRef, on: Boolean) = asking { connection(ref.computer).setUltracode(ref.session, on) }

    /** Ends a run of ultracode with all of its agents. */
    suspend fun stopRun(ref: SessionRef, run: String) = asking { connection(ref.computer).stopRun(ref.session, run) }

    /** The model that a new task begins on when nobody chooses one; null where the computer does not say. */
    suspend fun newTaskModel(computer: String): ModelChoice? = asking { connection(computer).newTaskModel()?.toModel() }

    /** Has a conversation go on in another model from its next message on. */
    suspend fun setModel(ref: SessionRef, model: ModelChoice) = asking { connection(ref.computer).setModel(ref.session, model.toCore()) }

    /** Starts a task with its first message, whose [name] says the same as in [send]. [model]: null leaves it to the computer. */
    suspend fun startTask(
        computer: String,
        folder: String?,
        name: String,
        text: String,
        files: List<PromptFile> = emptyList(),
        model: ModelChoice? = null,
        ultracode: Boolean? = null,
    ): SessionRef = asking {
        val task = NewTask(model = model?.toCore(), files = files, name = name, folder = folder, text = text, ultracode = ultracode)
        SessionRef(computer, connection(computer).startTask(task).id)
    }

    suspend fun openTask(computer: String, folder: String?, name: String, model: ModelChoice? = null, ultracode: Boolean? = null): SessionRef = asking {
        SessionRef(computer, connection(computer).openTask(OpenTask(folder, model?.toCore(), ultracode, name)).id)
    }

    suspend fun archive(ref: SessionRef) = asking { connection(ref.computer).archive(ref.session) }

    suspend fun unarchive(ref: SessionRef) = asking { connection(ref.computer).unarchive(ref.session) }

    /** All tasks of a computer, archived ones among them, the newest first; those after [after]. */
    suspend fun every(computer: String, after: String?): Shelf = asking { connection(computer).allSessions(after).toModel(computer) }

    /** Archived tasks of a computer, the newest first; those after [after]. */
    suspend fun archived(computer: String, after: String?): Shelf = asking { connection(computer).archivedSessions(after).toModel(computer) }

    /** Tasks of a computer in which [words] were said, the best first. */
    suspend fun search(computer: String, words: String): List<FoundTask> = asking { connection(computer).search(words).map { it.toModel(computer) } }

    /** Sets a goal where there is none, or changes the one there is, for [minutes] at most. */
    suspend fun setGoal(ref: SessionRef, words: String, minutes: Int?) = asking { connection(ref.computer).setGoal(ref.session, words, minutes?.toUInt()) }

    suspend fun controlGoal(ref: SessionRef, act: ModelGoalAct) = asking { connection(ref.computer).controlGoal(ref.session, act.toCore()) }

    /** What going back to the message of a row would take along. */
    suspend fun outlook(ref: SessionRef, message: String): ModelGoingBack = asking { connection(ref.computer).outlook(ref.session, message).toModel() }

    suspend fun goBack(ref: SessionRef, back: ModelBack): ModelWentBack = asking { connection(ref.computer).goBack(ref.session, back.toCore()).toModel() }

    /** Goes on with an undo that waits for the person, or gives it up. */
    suspend fun settleUndo(ref: SessionRef, operation: String, goOn: Boolean): ModelWentBack =
        asking { connection(ref.computer).settleUndo(ref.session, operation, goOn).toModel() }

    /** A new conversation with what was said before the message of a [row], or up to the end of the turn that it ends. This one stays as it is. */
    suspend fun branchOff(ref: SessionRef, row: String): ModelBranch = asking { connection(ref.computer).branchOff(ref.session, row).toModel(ref.computer) }

    /** What has changed in the project of [ref] since its last commit; null without a project, and where it is no repository. */
    suspend fun projectChanges(ref: SessionRef): ModelProjectChanges? = asking { connection(ref.computer).projectChanges(ref.session)?.toModel() }

    /** The lines that have changed in the file at [path]; null where they cannot be shown. */
    suspend fun changeOf(of: ModelChangesOf, path: String): ModelChange? = asking { connection(of.ref.computer).changeOf(of.toCore(), path)?.toModel() }

    /** Takes back what a turn did to files, or does it [again]. */
    suspend fun undoChanges(ref: SessionRef, checkpoint: String, again: Boolean): ModelUndoTold =
        asking { connection(ref.computer).undoChanges(ref.session, checkpoint, again).toModel() }

    /** The skills that a message can name [here]. */
    suspend fun skills(computer: String, here: ModelHere): List<ModelSkillName> = asking {
        connection(computer).skillsHere(here.toCore()).map { ModelSkillName(it.name, it.about, it.plugin) }
    }

    /** Files and folders of the project [here] whose names answer [words], the best first. */
    suspend fun projectFiles(computer: String, here: ModelHere, words: String): List<String> = asking { connection(computer).filesHere(here.toCore(), words) }

    suspend fun rename(ref: SessionRef, title: String) = asking { connection(ref.computer).renameConversation(ref.session, title) }

    /** Puts a summary in place of what was said so far, at the end of the turn if one runs. It comes back at the end, and tells of a failure. */
    suspend fun compact(ref: SessionRef): Uncompacted? = asking { connection(ref.computer).compact(ref.session)?.let { Uncompacted(it.why) } }

    /** Empties the context of the model. What was said stays to be read. False: there was nothing in it. */
    suspend fun clearContext(ref: SessionRef): Boolean = asking { connection(ref.computer).clearContext(ref.session).cleared }

    /** Cuts the stored record of a conversation off where the damage in it begins. */
    suspend fun repair(ref: SessionRef) = asking { connection(ref.computer).repairConversation(ref.session) }

    /** A new conversation with all that can be read of this one. */
    suspend fun copyWhole(ref: SessionRef): SessionRef = asking { SessionRef(ref.computer, connection(ref.computer).copyConversation(ref.session)) }

    suspend fun thumbnail(computer: String, reference: String): ByteArray? = asking { connection(computer).thumbnail(reference) }

    suspend fun more(computer: String) = asking { connection(computer).moreSessions() }

    /** The models that a setting of the computer can have, with how much each can be told to think. */
    suspend fun models(computer: String): List<ModelGroup> = asking { connection(computer).models().map { it.withEfforts() } }

    /** A [page] of the computer's settings. */
    suspend fun settings(computer: String, page: String): SettingsAnswer = answering { connection(computer).settingsPage(page) }

    /** Changes one [setting] there. The answer is the page as it is then: that above it once what it was about is gone. */
    suspend fun set(computer: String, page: String, setting: String, change: Change): SettingsAnswer =
        answering { connection(computer).changeSetting(page, setting, change.toCore()) }

    private inline fun answering(call: () -> SettingsPage): SettingsAnswer = try {
        SettingsAnswer.There(call().toModel())
    } catch (refused: SettingsRefused) {
        when (refused) {
            is SettingsRefused.OldComputer -> {
                SettingsAnswer.OldComputer
            }

            is SettingsRefused.Gone -> {
                SettingsAnswer.Gone
            }

            is SettingsRefused.Said -> {
                SettingsAnswer.Refused(refused.reason.toModel())
            }

            is SettingsRefused.Client -> {
                val failure = refused.error
                note("${failure::class.simpleName}: ${failure.message}")
                SettingsAnswer.Failed(sure = failure !is PhoneFailure.Unknown, away = failure is PhoneFailure.Lost || failure is PhoneFailure.Closed)
            }
        }
    } catch (_: RefusedException) {
        // It is not connected to any more.
        SettingsAnswer.Failed(sure = true, away = true)
    }

    /** Opens the way to a page that a program on the computer serves at [port]. Whoever asks for it ends it. */
    suspend fun openPage(computer: String, port: Int): PageWayInterface = try {
        connection(computer).openPage(port.toUShort())
    } catch (refusal: PageRefusal) {
        throw PageException(refusal.toModel())
    } catch (_: RefusedException) {
        throw PageException(PageTrouble.Away)
    }

    /** The file at [path], which an answer in the conversation [ref] names. */
    suspend fun findFile(ref: SessionRef, path: String): ModelSeenFile = seeing { connection(ref.computer).findFile(ref.session, path).toModel() }

    /** A part of a text, from where the part before it says that it goes on; 0 is its beginning. */
    suspend fun fileText(computer: String, file: ModelSeenFile, from: Int): ModelSeenText =
        seeing { connection(computer).fileText(file.toCore(), from.toUInt()).toModel() }

    /** A picture as it fits into [width] and [height]. */
    suspend fun filePicture(computer: String, file: ModelSeenFile, width: Int, height: Int): ModelSeenPicture =
        seeing { connection(computer).filePicture(file.toCore(), width.toUInt(), height.toUInt()).toModel() }

    /** A [page] of a document, from 0. It is [width] points wide, or narrower where more would show nothing more. */
    suspend fun filePage(computer: String, file: ModelSeenFile, page: Int, width: Int, password: String?): ModelSeenPage =
        seeing { connection(computer).filePage(file.toCore(), page.toUInt(), width.toUInt(), password).toModel() }

    private inline fun <T> seeing(call: () -> T): T = try {
        call()
    } catch (failure: SeenFailure) {
        throw SeenException(failure.toModel())
    } catch (_: RefusedException) {
        throw SeenException(SeenTrouble.Away)
    }

    private inline fun <T> looking(call: () -> T): T = try {
        call()
    } catch (failure: FolderFailure) {
        throw FolderException(failure.toModel())
    } catch (_: RefusedException) {
        throw FolderException(FolderTrouble.Away)
    }

    private inline fun <T> asking(call: () -> T): T = try {
        call()
    } catch (failure: PhoneFailure) {
        note("${failure::class.simpleName}: ${failure.message}")
        throw RefusedException(
            when (failure) {
                is PhoneFailure.Lost -> Refusal.Lost

                is PhoneFailure.Closed -> Refusal.Closed

                is PhoneFailure.Unknown -> Refusal.Unsure

                is PhoneFailure.NotAsked, is PhoneFailure.WrongAnswer, is PhoneFailure.Refused, is PhoneFailure.Protocol, is PhoneFailure.File,
                -> Refusal.Refused
            },
            failure.message,
            (failure as? PhoneFailure.File)?.let { RefusedFile(it.file, it.why) },
        )
    }

    /** The rules that would let the command of this request run without a question from now on. */
    suspend fun rulesFor(ref: RequestRef): List<String> = asking { connection(ref.computer).rulesFor(ref.id) }

    /**
     * Gives the person's decision on a request, once: false when there is one already that is on its way or has arrived. Whoever calls
     * this twice in the same moment gets false the second time. [heard] is told what became of it, also when the request is gone by then.
     */
    fun decide(ref: RequestRef, decision: Decision, heard: (Fate) -> Unit = {}): Boolean {
        var mine = false
        decided.update { all ->
            mine = all[ref].let { it == null || it == Fate.Failed }
            if (mine) all + (ref to Fate.Going(decision.kept())) else all
        }
        if (!mine) return false
        decidedAt[ref] = now()
        scope.launch {
            val fate =
                try {
                    connection(ref.computer).answer(ref.id, decision.toCore())
                    Fate.Taken(decision.kept())
                } catch (_: PhoneFailure.NotAsked) {
                    Fate.TooLate
                } catch (failure: PhoneFailure) {
                    note("${failure::class.simpleName}: ${failure.message}")
                    Fate.Failed
                } catch (_: RefusedException) {
                    Fate.Failed
                }
            decidedAt -= ref
            val asked = shown.value.any { computer -> computer.requests.any { it.ref == ref } }
            // Once the request is gone from the list nobody asks what became of it.
            decided.update { all -> if (asked) all + (ref to fate) else all - ref }
            heard(fate)
        }
        return true
    }

    companion object {
        private val LINGER = 20.seconds
        private val BROKEN_WITHIN = 5.minutes
        private const val BROKEN_AT_MOST = 3
    }
}
