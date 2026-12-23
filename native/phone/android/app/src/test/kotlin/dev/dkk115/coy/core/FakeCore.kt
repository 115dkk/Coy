package dev.dkk115.coy.core

import kotlinx.coroutines.CompletableDeferred

/** A core that does what a test says. It tells its news to whoever connected last. */
class FakeCore {
    val told = ArrayList<PhoneObserver>()
    val asked = ArrayList<String>()
    val answers = ArrayList<Pair<String, Answer>>()

    /** What it answers with; a test holds an answer back by leaving it open. */
    var onAnswer: suspend (String) -> Unit = {}
    var onSend: suspend (String, String) -> String = { _, _ -> "coy-phone-${asked.size}" }
    var onStart: suspend (String?, String) -> SessionItem = { folder, text -> session("new", title = text, folder = folder) }
    var onOpen: suspend (String) -> Unit = {}

    val way: Way = { observer ->
        told += observer
        Connection()
    }

    fun tell(update: PhoneUpdate) = told.last().updated(update)

    fun online() = tell(PhoneUpdate.Link(LinkState.Online(INFO)))

    fun away(attempt: Int = 1, problem: LinkProblem? = LinkProblem.Unreachable) = tell(PhoneUpdate.Link(LinkState.Reconnecting(attempt.toUInt(), problem)))

    fun sessions(vararg edits: SessionEdit, more: Boolean = false) = tell(PhoneUpdate.Sessions(edits.toList(), more, known = true))

    fun rows(session: String, vararg edits: RowEdit, state: ConversationState? = null) = tell(PhoneUpdate.Conversation(session, edits.toList(), state))

    private inner class Connection : CoreConnectionInterface {
        override fun addHint(endpoint: String) = Unit

        override suspend fun answer(request: String, answer: Answer) {
            answers += request to answer
            onAnswer(request)
        }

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

        override fun networkChanged() {
            asked += "network"
        }

        override suspend fun openConversation(session: String) {
            asked += "open $session"
            onOpen(session)
        }

        override suspend fun projects() = listOf(Project("/w/app", "app"))

        override suspend fun refreshSessions() {
            asked += "refresh"
        }

        override suspend fun send(session: String, text: String): String {
            asked += "send $session $text"
            return onSend(session, text)
        }

        override suspend fun startTask(folder: String?, text: String): SessionItem {
            asked += "start $folder $text"
            return onStart(folder, text)
        }

        override suspend fun stop(session: String): String? = null

        override fun wake() {
            asked += "wake"
        }
    }

    companion object {
        val INFO = CoreInfo("1.0.0", "linux", browser = false, computer = false, voice = false, office = false, folders = false, downloads = false)

        /** A call that never ends. */
        suspend fun forever(): Nothing = CompletableDeferred<Nothing>().await()

        fun session(id: String, title: String = id, folder: String? = null, at: Long = 0, working: Boolean = false, asks: Boolean = false) =
            SessionItem(id, title, "", folder, at, working, asks, false)

        fun add(at: Int, vararg items: SessionItem) = SessionEdit.Splice(at.toUInt(), 0u, items.toList())

        fun cut(at: Int, remove: Int, vararg items: SessionItem) = SessionEdit.Splice(at.toUInt(), remove.toUInt(), items.toList())

        fun reply(id: String, text: String) = RowItem(id, null, RowContent.Reply(text))

        fun person(id: String, text: String, vararg names: String, at: Long? = null) = RowItem(id, at, RowContent.Person(text, names.toList(), emptyList()))

        fun rowsAt(at: Int, remove: Int, vararg rows: RowItem) = RowEdit.Splice(at.toUInt(), remove.toUInt(), rows.toList())

        fun row(at: Int, row: RowItem) = RowEdit.Replace(at.toUInt(), row)

        fun request(id: String, session: String, at: Long = 0) = Request(id, session, RequestKind.Tool("bash", "ls", Lasting.SESSION), null, "/w", at, null)

        fun state(working: Boolean = false, waiting: List<WaitingMessage> = emptyList()) =
            ConversationState("A title", working, null, waiting, null, null, null)
    }
}
