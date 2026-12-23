package dev.dkk115.coy.core

import dev.dkk115.coy.model.About
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.Row
import dev.dkk115.coy.model.Session
import dev.dkk115.coy.model.Request as ModelRequest

/**
 * What one connection has told: the lists that its edits are made on. A new connection tells everything from the beginning, so each has a
 * mirror of its own. Edits that do not fit throw [WrongList].
 *
 * It is only touched by the one thread that a connection tells its news on, but for the conversations that are opened and closed.
 */
internal class Mirror(private val computer: String) {
    var link: Link = Link.Connecting()
        private set
    var sessions: List<Session> = emptyList()
        private set
    var known = false
        private set
    var more = false
        private set
    var requests: List<ModelRequest> = emptyList()
        private set

    class Open(val rows: List<Row>, val about: About?)

    private val open = HashMap<String, Open>()

    /** The rows of [session] are told from their beginning. */
    @Synchronized
    fun opens(session: String) {
        open[session] = Open(emptyList(), null)
    }

    @Synchronized
    fun closes(session: String) {
        open.remove(session)
    }

    fun take(state: LinkState) {
        link = state.toModel()
    }

    fun take(update: PhoneUpdate.Sessions) {
        val next = ArrayList(sessions)
        for (edit in update.edits) {
            when (edit) {
                is SessionEdit.Splice -> next.splice(edit.at.place(), edit.remove.place(), edit.insert.map { it.toModel(computer) })
                is SessionEdit.Replace -> next.replace(edit.at.place(), edit.item.toModel(computer)) { it.ref.session }
            }
        }
        sessions = next.onlyOnce { it.ref.session }
        known = update.known
        more = update.more
    }

    fun take(update: PhoneUpdate.Requests) {
        requests = update.requests.map { it.toModel(computer) }
    }

    /** The conversation as it is now; null when nobody follows it here any more and the news of it came late. */
    @Synchronized
    fun take(update: PhoneUpdate.Conversation): Open? {
        val before = open[update.session] ?: return null
        val next = ArrayList(before.rows)
        var moved = false
        for (edit in update.edits) {
            when (edit) {
                is RowEdit.Splice -> {
                    next.splice(edit.at.place(), edit.remove.place(), edit.insert.map { it.toModel(computer) })
                    moved = true
                }

                is RowEdit.Replace -> {
                    next.replace(edit.at.place(), edit.item.toModel(computer)) { it.id }
                }
            }
        }
        if (moved) next.onlyOnce { it.id }
        return Open(next, update.state?.toModel() ?: before.about).also { open[update.session] = it }
    }
}
