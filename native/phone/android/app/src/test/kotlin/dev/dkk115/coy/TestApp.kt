package dev.dkk115.coy

import dev.dkk115.coy.core.Book
import dev.dkk115.coy.core.BookTrouble
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.Paired
import dev.dkk115.coy.core.PairingTry
import dev.dkk115.coy.core.PhoneKey
import dev.dkk115.coy.core.PlainShelf
import dev.dkk115.coy.core.ReachFailure
import dev.dkk115.coy.core.RustBook
import dev.dkk115.coy.core.Way
import dev.dkk115.coy.core.phoneSettings
import kotlinx.coroutines.CompletableDeferred

/** The app as it is, with a book of computers that a test writes. */
class TestApp : CoyApp() {
    val book = FakeBook()

    /** With a core that really runs, the library's own; the key is in memory, since the Keystore is a device's. */
    override fun book(): Book =
        if (System.getProperty("coy.pairing") == null) book else RustBook.of(this, PhoneKey(PlainShelf())) { phoneSettings(this, BuildConfig.VERSION_NAME) }
}

/** Computers that a test makes up. One is connected by the code "coy-pair:1:" and its name. */
class FakeBook : Book {
    val paired = LinkedHashMap<String, Paired>()
    val cores = HashMap<String, FakeCore>()
    var trouble: BookTrouble? = null

    /** The digits, and the verdict of the person at the computer: a test gives them, or a failure. */
    var digits = CompletableDeferred<String>()
    var verdict = CompletableDeferred<Unit>()
    val cancelled = ArrayList<String>()
    var tries = 0

    override suspend fun open() = trouble

    override suspend fun list() = paired.values.toList()

    override suspend fun rename(id: String, name: String) {
        paired[id] = paired.getValue(id).copy(name = name.ifEmpty { id })
    }

    override suspend fun remove(id: String) {
        paired -= id
    }

    override fun way(one: Paired): Way = cores.getOrPut(one.id, ::FakeCore).way

    override suspend fun pair(code: String): PairingTry {
        val name = code.removePrefix("coy-pair:1:")
        if (name == code || name.isEmpty()) throw ReachFailure.Invitation()
        tries++
        return object : PairingTry {
            override suspend fun compare() = digits.await()

            override suspend fun finish(): Paired {
                verdict.await()
                return Paired(name, "$name-$tries", name, pairedAt = 0).also { paired[name] = it }
            }

            override fun cancel() {
                cancelled += name
            }
        }
    }
}
