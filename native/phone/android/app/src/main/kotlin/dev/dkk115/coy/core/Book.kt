package dev.dkk115.coy.core

import android.content.Context
import android.content.SharedPreferences
import androidx.core.content.edit
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File

/** A computer that this phone is connected with, as it stands in the file of the connections. Times are epoch ms. */
data class Paired(
    /** The computer's key names it: it stays the same when the phone is connected with it a second time, and so do the drafts. */
    val id: String,
    /** What the two call this one connection. */
    val association: String,
    val name: String,
    val pairedAt: Long,
    val lastOnline: Long? = null,
)

/** Why the file of the connections could not be read as it was. */
enum class BookTrouble {
    /** It was damaged. A new one was begun, and the old one lies beside it. */
    Damaged,

    /** A newer version of the app wrote it. */
    Newer,

    /** The phone did not let it be read. */
    Closed,
}

/** One try with one code. */
interface PairingTry {
    /** Reaches the computer, and answers the six digits that both show. */
    suspend fun compare(): String

    /** Waits for the person at the computer. The connection is in the book when this returns. */
    suspend fun finish(): Paired

    /** Ends it, whatever it waits for. */
    fun cancel()
}

/** The computers that this phone is connected with, and how one more is. */
interface Book {
    /** Reads the file, and answers what was wrong with it. Everything else comes after this. */
    suspend fun open(): BookTrouble?

    suspend fun list(): List<Paired>

    /** An empty name goes back to the one that the computer gave itself. */
    suspend fun rename(id: String, name: String)

    suspend fun remove(id: String)

    fun way(one: Paired): Way

    /** Takes what a camera read. Throws [ReachFailure.Invitation] when that is no code of Coy's. */
    suspend fun pair(code: String): PairingTry
}

/** The book of the Rust library, in a folder that belongs to the app alone. The key stays in Android's Keystore. */
class RustBook(
    private val folder: File,
    private val key: PhoneKey,
    private val settings: () -> PhoneSettings,
    /** With which key of this phone each connection was made. A phone whose key was lost has another one by now. */
    private val marks: SharedPreferences,
    private val disk: CoroutineDispatcher = Dispatchers.IO,
) : Book {
    private var opened: Hosts? = null
    private val hosts get() = opened ?: throw ReachFailure.File("it was not opened")

    override suspend fun open(): BookTrouble? = withContext(disk) {
        CallbackThreads.keep()
        try {
            val book = Hosts.open(folder.path)
            opened = book
            if (book.problems().isEmpty()) null else BookTrouble.Damaged
        } catch (_: ReachFailure.FileVersion) {
            BookTrouble.Newer
        } catch (_: ReachFailure) {
            BookTrouble.Closed
        }
    }

    override suspend fun list(): List<Paired> = withContext(disk) { opened?.list().orEmpty().map { it.paired() } }

    override suspend fun rename(id: String, name: String) = withContext(disk) { of(id).forEach { hosts.rename(it.id, name) } }

    override suspend fun remove(id: String) = withContext(disk) {
        of(id).forEach {
            hosts.remove(it.id)
            marks.edit { remove(it.id) }
        }
    }

    private fun of(id: String) = hosts.list().filter { it.digest == id }

    override fun way(one: Paired): Way = { observer ->
        withContext(disk) {
            val then = markOf(one.association)
            val now = key.mark()
            // The computer would take a stranger's key for a phone that it has removed, and that is not what happened.
            if (then != null && now != null && then != now) throw ReachFailure.Key(PhoneKey.GONE)
        }
        CoreConnection.toHost(one.association, hosts, key, settings(), observer)
    }

    override suspend fun pair(code: String): PairingTry {
        val book = hosts
        val mark =
            withContext(disk) {
                try {
                    key.ready()
                } catch (failure: KeyFailure.Failed) {
                    throw ReachFailure.Key(failure.why)
                }
            }
        val own = settings()
        val pairing = PhonePairing.begin(code, key, own.device, android.os.Build.MODEL)
        return object : PairingTry {
            override suspend fun compare() = pairing.compare()

            override suspend fun finish(): Paired {
                val association = pairing.finish()
                return withContext(disk) {
                    try {
                        val host = association.host()
                        book.add(association)
                        remember(host.id, mark)
                        // The name that the person gave it before is still its name.
                        book.list().find { it.id == host.id }?.paired() ?: host.paired()
                    } catch (failure: ReachFailure) {
                        throw NotSaved(failure)
                    }
                }
            }

            override fun cancel() = pairing.cancel()
        }
    }

    internal fun markOf(association: String) = marks.getString(association, null)

    internal fun remember(association: String, mark: String) = marks.edit(commit = true) { putString(association, mark) }

    private fun Host.paired() = Paired(
        id = digest,
        association = id,
        name = name ?: hostName ?: digest.take(8),
        pairedAt = pairedAt.toLong() * 1_000,
        lastOnline = lastOnline?.let { it.toLong() * 1_000 },
    )

    companion object {
        fun of(context: Context, key: PhoneKey, settings: () -> PhoneSettings) =
            RustBook(context.filesDir.resolve("computers"), key, settings, context.getSharedPreferences("connections", Context.MODE_PRIVATE))
    }
}

/** The computer took the phone, and the phone could not write that down. */
class NotSaved(cause: Exception) : Exception(cause)
