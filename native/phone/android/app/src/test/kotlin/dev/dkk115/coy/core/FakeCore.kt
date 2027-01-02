package dev.dkk115.coy.core

import kotlinx.coroutines.CompletableDeferred

/** A core that does what a test says. It tells its news to whoever connected last. */
class FakeCore {
    val told = ArrayList<PhoneObserver>()
    val asked = ArrayList<String>()
    val answers = ArrayList<Pair<String, Answer>>()

    /** The names of the messages and tasks that came, each time they came. */
    val names = ArrayList<String>()
    val prompts = ArrayList<List<PromptFile>>()
    val openings = ArrayList<OpenTask>()

    /** What it answers with; a test holds an answer back by leaving it open. */
    var onThumbnail: suspend (String) -> ByteArray? = { null }
    var onAnswer: suspend (String) -> Unit = {}
    var onSend: suspend (String, String) -> Unit = { _, _ -> }
    var onStart: suspend (String?, String) -> SessionItem = { folder, text -> session("new", title = text, folder = folder) }
    var onStarting: suspend (String?, ModelChoice?, Boolean?) -> StartContext? = { _, _, _ -> null }
    var onOpen: suspend (String) -> Unit = {}
    var onNetwork: () -> Unit = {}

    var onPlan: suspend () -> Unit = {}

    /** What becomes of a way on that the person takes: null when it goes. */
    var onWay: suspend () -> NoWay? = { null }
    var onStopWaiting: suspend () -> Unit = {}
    var onModels: suspend () -> List<Provider> = { emptyList() }

    /** The model that the computer takes for a new task by itself, and what becomes of a change to another. */
    var onUsual: suspend () -> ModelChoice? = { null }
    var onSetModel: suspend (ModelChoice) -> Unit = {}

    /** The models that tasks were started on, the last one's at the end; null where it was left to the computer. */
    val startedOn = ArrayList<ModelChoice?>()

    /** Whether they were started with ultracode; null where that was left to the computer. */
    val startedWith = ArrayList<Boolean?>()
    var onUsualUltracode: suspend () -> Boolean? = { null }
    var onUltracode: suspend (Boolean) -> Unit = {}
    var onStopRun: suspend (String) -> Unit = {}
    var onArchive: suspend () -> Unit = {}
    var onUnarchive: suspend () -> Unit = {}
    var onArchived: suspend (String?) -> Found = { Found(emptyList(), null) }
    var onEvery: suspend (String?) -> Found = { Found(emptyList(), null) }
    var onProject: suspend () -> ProjectChanges? = { null }
    var onChange: suspend (String) -> Change? = { null }
    var onUndo: suspend (again: Boolean) -> UndoTold = { UndoTold(true, null, null, emptyList(), emptyList(), null) }
    var onSideQuestion: (String, String) -> Unit = { _, _ -> }
    var onSideModel: suspend (ModelChoice?) -> SideTrouble? = { null }
    var onSideStop: suspend () -> SideTrouble? = { null }
    var onSideClear: suspend () -> SideTrouble? = { null }
    var onGoal: suspend () -> Unit = {}
    var onOutlook: suspend (String) -> GoingBack = { GoingBack.Ask(Asked(emptyList(), emptyList(), emptyList(), emptyList())) }
    var onBack: suspend (Back) -> WentBack = { WentBack(null, null, null, null) }
    var onSettle: suspend (goOn: Boolean) -> WentBack = { WentBack(null, null, null, null) }
    var onBranch: suspend (String) -> Branch = { throw PhoneFailure.Refused(null, "no") }
    var onSkills: suspend (Here) -> List<SkillName> = { emptyList() }
    var onFilesHere: suspend (Here, String) -> List<String> = { _, _ -> emptyList() }
    var onSearch: suspend (String) -> List<FoundSession> = { emptyList() }
    var onCompact: suspend () -> NotCompacted? = { null }
    var onClear: suspend () -> Boolean = { true }
    var onRepair: suspend () -> Unit = {}
    var onCopy: suspend () -> String = { "copy" }
    var onSize: suspend (Long) -> Unit = {}

    var onPlaces: suspend () -> List<FolderPlace> = { emptyList() }
    var onLook: suspend (String?) -> FolderShown = { throw FolderFailure.Gone() }
    var onMake: suspend (String, String) -> FolderShown = { _, _ -> throw FolderFailure.Unwritable() }
    var onRules: suspend (String) -> List<String> = { emptyList() }

    /** The way to a page of the computer, by its port. */
    var onPage: suspend (Int) -> PageWay = { throw PageRefusal.Nobody() }

    /** The files that an answer can name: what is found at a path, and what is read of it. */
    var onFile: suspend (String) -> SeenFile = { throw SeenFailure.Gone() }
    var onText: suspend (SeenFile, Int) -> SeenText = { _, _ -> throw SeenFailure.Failed() }
    var onPicture: suspend (SeenFile, Int, Int) -> SeenPicture = { _, _, _ -> throw SeenFailure.Failed() }
    var onDocument: suspend (page: Int, width: Int, password: String?) -> SeenPage = { _, _, _ -> throw SeenFailure.NoOffice() }
    var onChoose: suspend (String) -> Project = { Project(it, it.substringAfterLast('/')) }

    var onHookChange: suspend (String) -> HookFailure? = { null }
    var onHookWatch: (HookTarget) -> Unit = {}

    /** The computer's settings: a page as it is asked for, and what becomes of a change. */
    var onSettings: suspend (String) -> SettingsPage = { SettingsPage(it, Say("Settings", emptyMap(), false), emptyList(), false) }
    var onSetting: suspend (String, String, SettingChange) -> SettingsPage = { page, _, _ -> onSettings(page) }

    /** The files of each connection, the last one's at the end. */
    val files = ArrayList<FakeFiles>()

    /** Tells how the files stand, the newest first. */
    fun files(vararg items: FileItem, known: Boolean = true) = files.last().tell(items.toList(), known)

    val way: Way = { observer ->
        told += observer
        Connection()
    }

    fun tell(update: PhoneUpdate) = told.last().updated(update)

    fun online(from: ConnectedFrom = ConnectedFrom.HOME, update: ComputerUpdate? = null) =
        tell(PhoneUpdate.Link(LinkState.Online(INFO.copy(connectedFrom = from, computerUpdate = update))))

    fun away(attempt: Int = 1, problem: LinkProblem? = LinkProblem.Unreachable) = tell(PhoneUpdate.Link(LinkState.Reconnecting(attempt.toUInt(), problem)))

    fun sessions(vararg edits: SessionEdit, more: Boolean = false) = tell(PhoneUpdate.Sessions(edits.toList(), more, known = true))

    fun rows(session: String, vararg edits: RowEdit, state: ConversationState? = null) = tell(PhoneUpdate.Conversation(session, edits.toList(), state))

    private inner class Connection : CoreConnectionInterface {
        override fun addHint(endpoint: String) = Unit

        override suspend fun answer(request: String, answer: Answer) {
            answers += request to answer
            onAnswer(request)
        }

        override fun files(desk: FileDesk, observer: FilesObserver): CoreFiles = FakeFiles(observer).also { files += it }

        override fun closeConversation(session: String) {
            asked += "close $session"
        }

        override fun core() = CoreRef("home", "Home")

        override suspend fun disconnect() {
            asked += "disconnect"
        }

        override suspend fun moreSessions() {
            asked += "more"
        }

        var own = emptyList<OwnNetwork>()

        override fun setOwnNetworks(networks: List<OwnNetwork>) {
            own = networks
        }

        override fun networkChanged() {
            asked += "network"
            onNetwork()
        }

        override suspend fun openConversation(session: String) {
            asked += "open $session"
            onOpen(session)
        }

        override suspend fun projects() = listOf(Project("/w/app", "app"))

        override suspend fun folderPlaces() = onPlaces()

        override suspend fun lookInto(path: String?): FolderShown {
            asked += "look ${path.orEmpty()}"
            return onLook(path)
        }

        override suspend fun makeFolder(parent: String, name: String): FolderShown {
            asked += "make $name in $parent"
            return onMake(parent, name)
        }

        override suspend fun rulesFor(request: String) = onRules(request)

        override suspend fun openPage(port: UShort): PageWay {
            asked += "page $port"
            return onPage(port.toInt())
        }

        override suspend fun findFile(session: String, path: String): SeenFile {
            asked += "find $session $path"
            return onFile(path)
        }

        override suspend fun fileText(file: SeenFile, from: UInt): SeenText {
            asked += "text ${file.rel} $from"
            return onText(file, from.toInt())
        }

        override suspend fun filePicture(file: SeenFile, width: UInt, height: UInt): SeenPicture {
            asked += "picture ${file.rel} ${width}x$height"
            return onPicture(file, width.toInt(), height.toInt())
        }

        override suspend fun filePage(file: SeenFile, page: UInt, width: UInt, password: String?): SeenPage {
            asked += "page $page of ${file.rel} $width"
            return onDocument(page.toInt(), width.toInt(), password)
        }

        override suspend fun chooseFolder(path: String): Project {
            asked += "choose $path"
            return onChoose(path)
        }

        override suspend fun refreshSessions() {
            asked += "refresh"
        }

        override suspend fun send(session: String, message: Message): String {
            asked += "send $session ${message.text}"
            prompts += message.files
            names += message.name
            onSend(session, message.text)
            return message.name
        }

        override suspend fun startTask(task: NewTask): SessionItem {
            asked += "start ${task.folder} ${task.text}"
            startedOn += task.model
            startedWith += task.ultracode
            prompts += task.files
            names += task.name
            return onStart(task.folder, task.text)
        }

        override suspend fun openTask(task: OpenTask): SessionItem {
            openings += task
            startedOn += task.model
            startedWith += task.ultracode
            return onStart(task.folder, "")
        }

        override suspend fun archive(session: String) {
            asked += "archive $session"
            onArchive()
        }

        override suspend fun unarchive(session: String) {
            asked += "unarchive $session"
            onUnarchive()
        }

        override suspend fun allSessions(after: String?): Found {
            asked += "every $after"
            return onEvery(after)
        }

        override fun watchHooks(target: HookTarget) {
            asked += "watch hooks $target"
            onHookWatch(target)
        }

        override fun unwatchHooks(target: HookTarget) {
            asked += "unwatch hooks $target"
        }

        override suspend fun setHook(name: String, on: Boolean) = hookChange("switch $name $on")

        override suspend fun setAllHooks(on: Boolean) = hookChange("all $on")

        override suspend fun answerHookFolder(path: String, answer: FolderAnswer) = hookChange("answer $path $answer")

        override suspend fun markHooksSeen(path: String) = hookChange("seen $path")

        private suspend fun hookChange(change: String): HookFailure? {
            asked += change
            return onHookChange(change)
        }

        override fun watchSideChat(session: String) {
            asked += "watch $session"
        }

        override fun unwatchSideChat(session: String) {
            asked += "unwatch $session"
        }

        override fun askBeside(session: String, question: String) {
            asked += "beside $session $question"
            onSideQuestion(session, question)
        }

        override suspend fun chooseSideModel(choice: ModelChoice?): SideTrouble? {
            asked += "side model $choice"
            return onSideModel(choice)
        }

        override suspend fun stopSideChat(session: String): SideTrouble? {
            asked += "side stop $session"
            return onSideStop()
        }

        override suspend fun clearSideChat(session: String): SideTrouble? {
            asked += "side clear $session"
            return onSideClear()
        }

        override suspend fun setGoal(session: String, words: String, minutes: UInt?) {
            asked += "goal $session $words $minutes"
            onGoal()
        }

        override suspend fun controlGoal(session: String, act: GoalAct) {
            asked += "goal $session $act"
            onGoal()
        }

        override suspend fun outlook(session: String, message: String): GoingBack {
            asked += "outlook $session $message"
            return onOutlook(message)
        }

        override suspend fun goBack(session: String, back: Back): WentBack {
            asked += "back $session $back"
            return onBack(back)
        }

        override suspend fun settleUndo(session: String, operation: String, goOn: Boolean): WentBack {
            asked += "settle $session $operation $goOn"
            return onSettle(goOn)
        }

        override suspend fun branchOff(session: String, row: String): Branch {
            asked += "branch $session $row"
            return onBranch(row)
        }

        override suspend fun projectChanges(session: String): ProjectChanges? {
            asked += "project $session"
            return onProject()
        }

        override suspend fun changeOf(of: ChangesOf, path: String): Change? {
            asked += "change $of $path"
            return onChange(path)
        }

        override suspend fun undoChanges(session: String, checkpoint: String, again: Boolean): UndoTold {
            asked += (if (again) "reapply" else "undo") + " $session $checkpoint"
            return onUndo(again)
        }

        override suspend fun skillsHere(place: Here): List<SkillName> {
            asked += "skills $place"
            return onSkills(place)
        }

        override suspend fun filesHere(place: Here, words: String): List<String> {
            asked += "files $place $words"
            return onFilesHere(place, words)
        }

        override suspend fun archivedSessions(after: String?): Found {
            asked += "archived $after"
            return onArchived(after)
        }

        override suspend fun search(words: String): List<FoundSession> {
            asked += "search $words"
            return onSearch(words)
        }

        override suspend fun compact(session: String): NotCompacted? {
            asked += "compact $session"
            return onCompact()
        }

        override suspend fun readOlder(session: String) {
            asked += "older $session"
        }

        override suspend fun clearContext(session: String): ContextClear {
            asked += "clear $session"
            val cleared = onClear()
            return ContextClear(cleared, if (cleared) 38_413u else 0u)
        }

        override suspend fun repairConversation(session: String) {
            asked += "repair $session"
            onRepair()
        }

        override suspend fun copyConversation(session: String): String {
            asked += "copy $session"
            return onCopy()
        }

        override suspend fun renameConversation(session: String, title: String) {
            asked += "rename $session $title"
        }

        override suspend fun models(): List<Provider> = onModels()

        override suspend fun settingsPage(id: String): SettingsPage {
            asked += "settings $id"
            return onSettings(id)
        }

        override suspend fun changeSetting(page: String, setting: String, change: SettingChange): SettingsPage {
            asked += "set $page $setting"
            return onSetting(page, setting, change)
        }

        override suspend fun newTaskModel(): ModelChoice? = onUsual()

        override suspend fun newTaskUltracode(): Boolean? = onUsualUltracode()

        override suspend fun startingContext(folder: String?, model: ModelChoice?, ultracode: Boolean?): StartContext? = onStarting(folder, model, ultracode)

        override suspend fun setModel(session: String, choice: ModelChoice) {
            asked += "model $session ${choice.provider} ${choice.model} ${choice.effort}"
            onSetModel(choice)
        }

        override suspend fun askPlan(session: String, anew: Boolean) {
            asked += if (anew) "plan $session anew" else "plan $session"
            onPlan()
        }

        override suspend fun readSizes(session: String) {
            asked += "sizes $session"
        }

        override suspend fun setCacheKeep(session: String, keep: Boolean) {
            asked += "cache $session $keep"
        }

        override suspend fun updateComputer(act: UpdateAct) {
            asked += "update $act"
        }

        override suspend fun setContextSize(session: String, tokens: Long) {
            asked += "size $session $tokens"
            onSize(tokens)
        }

        override suspend fun lookForWays(session: String) {
            asked += "ways $session"
        }

        override suspend fun modelsToGoOn(session: String): List<Provider> {
            asked += "models $session"
            return onModels()
        }

        override suspend fun goOn(session: String, turn: String): NoWay? {
            asked += "go on $session $turn"
            return onWay()
        }

        override suspend fun goOnIn(session: String, turn: String, provider: String, model: String): NoWay? {
            asked += "go on $session $turn in $provider $model"
            return onWay()
        }

        override suspend fun goOnLater(session: String): NoWay? {
            asked += "go on $session later"
            return onWay()
        }

        override suspend fun stopWaiting(session: String) {
            asked += "stop waiting $session"
            onStopWaiting()
        }

        override suspend fun setUltracode(session: String, on: Boolean) {
            asked += "ultracode $session $on"
            onUltracode(on)
        }

        override suspend fun stopRun(session: String, runId: String) {
            asked += "stop run $session $runId"
            onStopRun(runId)
        }

        override suspend fun takeBack(session: String, name: String): String? = null

        override suspend fun thumbnail(reference: String): ByteArray? = onThumbnail(reference)

        override suspend fun stop(session: String): String? = null

        override fun wake() {
            asked += "wake"
        }
    }

    companion object {
        val INFO =
            CoreInfo(
                ConnectedFrom.HOME,
                "1.0.0",
                "linux",
                browser = false,
                computer = false,
                voice = false,
                office = false,
                folders = false,
                downloads = false,
            )

        /** A call that never ends. */
        suspend fun forever(): Nothing = CompletableDeferred<Nothing>().await()

        fun session(
            id: String,
            title: String = id,
            folder: String? = null,
            at: Long = 0,
            working: Boolean = false,
            asks: Boolean = false,
            far: HowFar? = null,
            goesOnAt: Long? = null,
        ) = SessionItem(id, title, "", folder, at, working, asks, false, far, goesOnAt)

        fun far(done: Int, of: Int, inHand: String? = null) = HowFar(done.toUInt(), of.toUInt(), inHand)

        /**
         * Steps as the library tells them. Each phase is a name, or null for the steps of none, and its steps; the one that is done or dropped is
         * told apart. The words stand for the id, so no two are the same.
         */
        fun steps(vararg phases: Pair<String?, List<StepItem>>, pace: StepsPace = StepsPace.GOES_ON, agents: List<AgentSteps> = emptyList()): Steps {
            val all = phases.flatMap { it.second }
            val left =
                phases
                    .map { (name, steps) ->
                        val heading =
                            when {
                                phases.size < 2 -> StepHeading.None
                                name == null -> StepHeading.Others
                                else -> StepHeading.Phase(name)
                            }
                        StepGroup(
                            heading,
                            steps.filter { it.state == StepState.OPEN || it.state == StepState.IN_HAND }.sortedBy { it.state != StepState.IN_HAND },
                        )
                    }.filter { it.steps.isNotEmpty() }
                    .sortedBy { group -> group.steps[0].state != StepState.IN_HAND }
            val done = all.filter { it.state == StepState.DONE }
            val dropped = all.filter { it.state == StepState.DROPPED }
            return Steps(far(done.size, all.size - dropped.size, left.firstOrNull()?.steps?.first()?.words), pace, left, dropped, done, agents)
        }

        fun stepItem(words: String, state: StepState = StepState.OPEN, note: String? = null) = StepItem("0 $words", words, note, state)

        fun add(at: Int, vararg items: SessionItem) = SessionEdit.Splice(at.toUInt(), 0u, items.toList())

        fun cut(at: Int, remove: Int, vararg items: SessionItem) = SessionEdit.Splice(at.toUInt(), remove.toUInt(), items.toList())

        fun reply(id: String, text: String, branches: Boolean = false, linked: String? = null) = RowItem(id, null, RowContent.Reply(text, branches, linked))

        /** A file of the project `/w/app`. */
        fun seen(rel: String, kind: SeenKind = SeenKind.TEXT, size: Long = 1_000): SeenFile {
            val path = "/w/app/$rel"
            return SeenFile("/w/app", rel, path, rel.substringAfterLast('/'), path.substringBeforeLast('/'), kind, size.toULong(), 0)
        }

        fun end(id: String) = RowItem(id, null, RowContent.TurnEnd(Ending.DONE, 5_000u, null, null, null))

        fun person(id: String, text: String, vararg names: String, at: Long? = null, returns: Boolean = false) =
            RowItem(id, at, RowContent.Person(text, names.toList(), emptyList(), returns, emptyList(), null))

        /** Files that an agent has sent: a name and the id of its transfer, or why it was kept back. */
        fun sent(id: String, vararg files: SentFile, here: Boolean = true, phone: String? = "Pixel") =
            RowItem(id, null, RowContent.Sent(here, phone, files.toList()))

        fun sentFile(name: String, transfer: String? = null, kept: String? = null, size: Long? = 1_000) = SentFile(name, size, transfer, kept)

        fun rowsAt(at: Int, remove: Int, vararg rows: RowItem) = RowEdit.Splice(at.toUInt(), remove.toUInt(), rows.toList())

        fun row(at: Int, row: RowItem) = RowEdit.Replace(at.toUInt(), row)

        fun request(id: String, session: String, at: Long = 0) =
            Request(id, session, RequestKind.Tool("bash", "ls", Lasting.SESSION, null, null), null, "/w", at, null)

        /** A command that asks, as the shared library tells of it. */
        fun command(id: String, session: String, asks: Asks, question: String, before: List<String> = emptyList(), command: String = "make", at: Long = 0) =
            Request(
                "command:$id",
                session,
                RequestKind.Command(
                    command,
                    said = null,
                    sure = true,
                    question = question,
                    before = before,
                    kind = asks,
                    yes = "Y".takeIf { asks == Asks.YES_NO },
                    no = "n".takeIf { asks == Asks.YES_NO },
                    takesAnswer = true,
                    canRunAgain = false,
                ),
                null,
                "/w",
                at,
                null,
            )

        fun file(
            id: String,
            state: FileState,
            comes: Boolean = true,
            name: String = "$id.mp4",
            size: Long = 1_000,
            held: Long = 0,
            why: FileProblem? = null,
            session: String? = null,
            agent: String? = null,
            place: String? = null,
            at: Long = 0,
            changedAt: Long = at,
            note: String? = null,
            told: Boolean = true,
        ) = FileItem(id, if (comes) FileWay.TO_PHONE else FileWay.TO_COMPUTER, name, size, agent, note, session, state, why, told, held, place, at, changedAt)

        fun state(
            working: Boolean = false,
            waiting: List<WaitingMessage> = emptyList(),
            use: ContextUse? = null,
            plan: Plan? = null,
            steps: Steps? = null,
            ways: WaysOn? = null,
            goesOnAt: Long? = null,
            model: ModelChoice? = null,
            ultracode: Boolean? = null,
            runs: List<Run> = emptyList(),
            cache: CacheView? = null,
            doing: Doing? = null,
            older: Older = Older.NOTHING,
        ) = ConversationState(
            null,
            null,
            "A title",
            working,
            doing,
            waiting,
            model?.provider,
            model?.model,
            model?.effort,
            use,
            plan,
            ultracode,
            runs,
            steps,
            ways,
            goesOnAt,
            cache,
            older = older,
        )

        /** The end of a turn that a limit has stopped until [until], or without one an error that may pass. */
        fun stopped(id: String, until: Long? = null, provider: String? = "Claude"): RowItem {
            val why = if (until == null) "The provider is busy right now." else "You reached the provider usage limit."
            return RowItem(id, null, RowContent.TurnEnd(Ending.FAILED, 5_000u, null, null, Failure(why, null, null, until?.let { UsedUp(provider, it) })))
        }

        fun ways(row: String, vararg ways: WayOn) = WaysOn(row, "attempt:$row", ways.toList())
    }
}

/** Where files are kept, for a test: it only remembers what it was told. */
class FakeDesk : FileDesk(NoHandle) {
    /** The rules that were given, the last one at the end. */
    val rules = ArrayList<Pair<Boolean, List<String>>>()
    val forgotten = ArrayList<String>()

    override fun letMove(all: Boolean, these: List<String>) {
        rules += all to these.sorted()
    }

    override suspend fun forget(core: String) {
        forgotten += core
    }
}

/** The files of one connection. What a person does is written down, and nothing comes of it by itself. */
class FakeFiles(private val observer: FilesObserver) : CoreFiles(NoHandle) {
    val did = ArrayList<String>()
    val sent = ArrayList<NewFile>()
    var stopped = false
    private var told = 0

    /** Whether what is sent is in the list at once, as with the real one. */
    var lists = true

    /** What happens between that and the word that it has been taken. */
    var onSend: suspend () -> Unit = {}
    private var items = emptyList<FileItem>()

    fun tell(items: List<FileItem>, known: Boolean = true) {
        this.items = items
        observer.updated(listOf(FileEdit.Splice(0u, told.toUInt(), items)), known)
        told = items.size
    }

    override suspend fun send(files: List<NewFile>) {
        sent += files
        if (!lists) return
        val new = files.map { FakeCore.file(it.id, FileState.UNHEARD, comes = false, name = it.name, session = it.session) }
        tell(new.asReversed() + items)
        onSend()
    }

    override fun accept(id: String) {
        did += "accept $id"
    }

    override fun refuse(id: String) {
        did += "refuse $id"
    }

    override fun pause(id: String) {
        did += "pause $id"
    }

    override fun resume(id: String) {
        did += "resume $id"
    }

    override fun cancel(id: String) {
        did += "cancel $id"
    }

    override suspend fun stop() {
        stopped = true
    }
}

/** The way to a page, which leads nowhere. */
class FakePage : PageWay(NoHandle) {
    var isOver = false

    override fun port() = 1.toUShort()

    override fun user() = "coy"

    override fun password() = "secret"

    override fun realm() = "Coy 1"

    override fun end() {
        isOver = true
    }
}
