package dev.dkk115.coy.core

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch

/** How far the connecting of a computer is. */
sealed interface Pairing {
    /** Waits for a code. [other]: the last one that was read is none of Coy's. */
    data class Scanning(val other: Boolean = false) : Pairing

    /** The code is read, and the phone has to allow the app to use the local network. */
    data object NeedsNetwork : Pairing

    data object Reaching : Pairing

    /** The phone shows [code], and the person types it at the computer. */
    data class Comparing(val code: String) : Pairing

    data class Done(val computer: Paired) : Pairing

    data class Over(val why: PairingEnd) : Pairing
}

/** Why no connection came about. Each has a sentence that says what happened and what helps. */
enum class PairingEnd { Expired, Used, Unreachable, Refused, TimedOut, Lost, Cancelled, Version, HostFailed, Key, NotSaved, Failed }

/**
 * Connects one more computer, from its code to the end. It lives as long as the app and not as long as a screen: whoever turns the phone, or
 * takes a call while they go to the computer, finds the six digits as they were.
 */
class Pairer(
    private val book: Book,
    private val scope: CoroutineScope,
    private val mayUseNetwork: () -> Boolean,
    private val note: (String) -> Unit = {},
    /** The computer is in the book now. */
    private val onPaired: (Paired) -> Unit,
) {
    private val now = MutableStateFlow<Pairing>(Pairing.Scanning())
    val state: StateFlow<Pairing> = now.asStateFlow()

    private var job: Job? = null
    private var trying: PairingTry? = null

    /** The last text that was no code of Coy's. The camera reads the same one many times in a second. */
    private var other: String? = null

    /** A camera read this. */
    fun read(text: String) {
        if (now.value !is Pairing.Scanning || job?.isActive == true || text == other) return
        if (!text.startsWith(ANY_VERSION)) {
            other = text
            now.value = Pairing.Scanning(other = true)
            return
        }
        run {
            val one =
                try {
                    book.pair(text)
                } catch (_: ReachFailure.Invitation) {
                    if (text.startsWith(THIS_VERSION)) {
                        other = text
                        now.value = Pairing.Scanning(other = true)
                    } else {
                        now.value = Pairing.Over(PairingEnd.Version)
                    }
                    return@run
                }
            trying = one
            if (mayUseNetwork()) connect(one) else now.value = Pairing.NeedsNetwork
        }
    }

    /** The camera sees nothing any more that would be a code. */
    fun lookedAway() {
        other = null
        if (now.value == Pairing.Scanning(other = true)) now.value = Pairing.Scanning()
    }

    /** The phone lets the app use the local network now. */
    fun networkAllowed() {
        val one = trying ?: return
        if (now.value == Pairing.NeedsNetwork) run { connect(one) }
    }

    private suspend fun connect(one: PairingTry) {
        now.value = Pairing.Reaching
        val code = one.compare()
        val computer =
            coroutineScope {
                // At the cable the computer is sure by itself and answers at once: digits that nobody is to type would only flash.
                val showing =
                    launch {
                        delay(AT_ONCE_MS)
                        now.value = Pairing.Comparing(code)
                    }
                one.finish().also { showing.cancelAndJoin() }
            }
        trying = null
        onPaired(computer)
        now.value = Pairing.Done(computer)
    }

    private fun run(work: suspend () -> Unit) {
        job =
            scope.launch {
                try {
                    work()
                } catch (stopped: CancellationException) {
                    throw stopped
                } catch (failure: Exception) {
                    note("no pairing: $failure")
                    trying = null
                    now.value = Pairing.Over(failure.toPairingEnd())
                }
            }
    }

    /** Waits for another code. */
    fun again() {
        stop()
        now.value = Pairing.Scanning()
    }

    /** The person leaves: what is under way is cancelled, and the computer hears of it. */
    fun leave() = again()

    private fun stop() {
        job?.cancel()
        job = null
        trying?.cancel()
        trying = null
        other = null
    }

    private companion object {
        /** What the codes of all versions of Coy begin with, and that of the one that this app reads. */
        const val ANY_VERSION = "coy-pair:"
        const val THIS_VERSION = "coy-pair:1:"

        const val AT_ONCE_MS = 400L
    }
}

private fun Exception.toPairingEnd(): PairingEnd = when (this) {
    is NotSaved -> {
        PairingEnd.NotSaved
    }

    is ReachFailure -> {
        when (this) {
            is ReachFailure.Expired -> PairingEnd.Expired

            is ReachFailure.Used -> PairingEnd.Used

            is ReachFailure.Unreachable -> PairingEnd.Unreachable

            is ReachFailure.Refused -> PairingEnd.Refused

            is ReachFailure.TimedOut -> PairingEnd.TimedOut

            is ReachFailure.Lost -> PairingEnd.Lost

            is ReachFailure.Cancelled -> PairingEnd.Cancelled

            is ReachFailure.Version -> PairingEnd.Version

            is ReachFailure.HostFailed -> PairingEnd.HostFailed

            is ReachFailure.Key -> PairingEnd.Key

            is ReachFailure.File, is ReachFailure.Damaged, is ReachFailure.FileVersion -> PairingEnd.NotSaved

            is ReachFailure.Invitation, is ReachFailure.Description, is ReachFailure.WrongStep, is ReachFailure.Missing, is ReachFailure.Conflict,
            is ReachFailure.Address, is ReachFailure.Protocol,
            -> PairingEnd.Failed
        }
    }

    else -> {
        PairingEnd.Failed
    }
}
