package dev.dkk115.coy.store

import android.content.SharedPreferences
import androidx.core.content.edit
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.SessionRef

/** When the person last had a conversation before them. */
data class LastTalk(val ref: SessionRef, val at: Long)

/** The conversation that was open last on each computer: what is shared a moment later is most likely about that. */
class LastTalks(private val kept: SharedPreferences, private val now: () -> Long = System::currentTimeMillis) {
    fun seen(ref: SessionRef) = kept.edit { putString(ref.computer, "${now()} ${ref.session}") }

    fun all(): List<LastTalk> = kept.all.mapNotNull { (computer, value) ->
        val (at, session) = (value as? String)?.split(' ', limit = 2)?.takeIf { it.size == 2 } ?: return@mapNotNull null
        LastTalk(SessionRef(computer, session), at.toLongOrNull() ?: return@mapNotNull null)
    }
}

/** Behind that nobody goes on with what they did before. */
const val RECENT_TALK_MS = 60 * 60_000L

/** The computer that a share goes to when the person says nothing: that of the last conversation, else one that is there. */
fun computerFor(computers: List<Computer>, talks: List<LastTalk>, now: Long): Computer? {
    val open = computers.filter { it.link !is Link.Ended }
    val last = talks.filter { now - it.at < RECENT_TALK_MS }.maxByOrNull { it.at }
    return open.find { it.id == last?.ref?.computer } ?: open.find { it.there } ?: open.firstOrNull()
}

/** The conversation that it goes into; null for the computer's downloads. */
fun talkFor(computer: Computer, talks: List<LastTalk>, now: Long): SessionRef? =
    talks.find { it.ref.computer == computer.id && now - it.at < RECENT_TALK_MS }?.ref?.takeIf { ref -> computer.sessions.any { it.ref == ref } }
