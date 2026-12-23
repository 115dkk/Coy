package dev.dkk115.coy.store

import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.Session
import dev.dkk115.coy.model.SessionRef
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.security.MessageDigest

/**
 * What was last known of each computer, so that the first thing an app shows that was just started is not an empty screen: its sessions, their
 * names and times. A file for each, in the app's own folder. No conversation is in there, and no request: whether that still waits only the
 * computer can say.
 */
class Remembered(private val folder: File) {
    private class Written(val lines: String, val at: Long)

    private val written = HashMap<String, Written>()

    /** Read before anything is drawn. It is a page or two of text for each computer. */
    fun read(): List<Computer> = folder.listFiles { file -> file.name.endsWith(END) }.orEmpty().mapNotNull(::read).sortedBy { it.name }

    private fun read(file: File): Computer? = try {
        JSONObject(file.readText()).computer()
    } catch (_: IOException) {
        null
    } catch (_: JSONException) {
        // It is told anew in a moment.
        null
    }

    /** [now]: when a computer was last there that is there still. It is written for that alone only [atOnce], or once in a while. */
    @Synchronized
    fun keep(computer: Computer, now: Long, atOnce: Boolean = false) {
        // One that has told nothing yet knows less than what is written.
        if (!computer.known) return
        val list = JSONArray(computer.sessions.take(ENOUGH).map { it.json() })
        val lines = JSONObject().put("name", computer.name).put("sessions", list)
        val at = if (computer.there) now else computer.lastThere ?: now
        val before = written[computer.id]
        if (before?.lines == lines.toString() && at - before.at < (if (atOnce) 1 else A_WHILE_MS)) return
        try {
            val text = lines.toString()
            file(computer.id).replaceWith(lines.put("id", computer.id).put("at", at).toString())
            written[computer.id] = Written(text, at)
        } catch (_: IOException) {
            // The disk is full. The computer tells it again.
        }
    }

    @Synchronized
    fun forget(id: String) {
        written -= id
        file(id).delete()
    }

    private fun file(id: String): File {
        val name = MessageDigest.getInstance("SHA-256").digest(id.toByteArray()).joinToString("") { "%02x".format(it) }
        return File(folder, "$name$END")
    }

    private fun Session.json() = JSONObject()
        .put("id", ref.session)
        .put("title", title)
        .put("begins", begins)
        .put("folder", folder)
        .put("at", activeAt)
        .put("working", working)
        .put("said", said?.take(SAID))

    private fun JSONObject.computer(): Computer {
        val id = getString("id")
        val sessions = getJSONArray("sessions")
        return Computer(
            id = id,
            name = getString("name"),
            lastThere = getLong("at"),
            sessions = List(sessions.length()) { sessions.getJSONObject(it).session(id) },
        )
    }

    private fun JSONObject.session(computer: String): Session {
        fun text(name: String) = if (isNull(name)) null else getString(name)
        return Session(
            ref = SessionRef(computer, getString("id")),
            title = getString("title"),
            begins = getString("begins"),
            folder = text("folder"),
            activeAt = getLong("at"),
            working = getBoolean("working"),
            waitsFor = null,
            said = text("said"),
        )
    }

    private companion object {
        const val END = ".json"
        const val A_WHILE_MS = 60_000L

        /** More than anybody scrolls through before the computer is there. */
        const val ENOUGH = 60

        /** Two lines of it are shown. */
        const val SAID = 400
    }
}
