package dev.dkk115.coy.store

import android.content.SharedPreferences
import android.os.SystemClock
import androidx.core.content.edit
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * The lock on the app, for a phone that is lent or lies open. It asks for whoever holds the phone, as the phone itself does; the connections go
 * on behind it. [possible]: the phone has a lock of its own. Without one there is nothing to ask for, and nobody is to be locked out.
 */
class Lock(private val kept: SharedPreferences, private val possible: () -> Boolean, private val now: () -> Long = SystemClock::elapsedRealtime) {
    private val wanted = MutableStateFlow(kept.getBoolean(ON, false))

    /** The person wants one. */
    val on: StateFlow<Boolean> = wanted.asStateFlow()

    // An app that has just been started has shown nothing yet.
    private val shut = MutableStateFlow(wanted.value && possible())

    /** Nothing of the app may be seen before [opened]. */
    val closed: StateFlow<Boolean> = shut.asStateFlow()

    private var leftAt: Long? = null

    fun set(on: Boolean) {
        wanted.value = on
        kept.edit { putBoolean(ON, on) }
        if (!on) shut.value = false
    }

    /** The app is not in sight any more. */
    fun left() {
        leftAt = now()
    }

    /** It is in sight again, and this comes before anything of it is drawn. */
    fun back() {
        val at = leftAt ?: return
        leftAt = null
        if (wanted.value && possible() && now() - at >= AWAY_MS) shut.value = true
    }

    /** The phone knows the person. */
    fun opened() {
        shut.value = false
    }

    companion object {
        private const val ON = "on"
        const val AWAY_MS = 60_000L
    }
}
