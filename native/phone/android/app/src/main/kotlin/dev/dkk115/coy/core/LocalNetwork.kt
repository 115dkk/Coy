package dev.dkk115.coy.core

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * Whether the phone lets the app speak to the computers of its own network. From Android 17 on that takes the person's leave, and without it
 * nothing says so: a connection just gets no answer, as from a computer that is switched off.
 */
class LocalNetwork(private val context: Context) {
    private val now = MutableStateFlow(ask())
    val allowed: StateFlow<Boolean> = now.asStateFlow()

    /** Looks again: the person may have been to the phone's settings. Who takes the leave away there ends the app with it. */
    fun look() {
        now.value = ask()
    }

    private fun ask() = Build.VERSION.SDK_INT < SINCE || context.checkSelfPermission(PERMISSION) == PackageManager.PERMISSION_GRANTED

    companion object {
        private const val SINCE = Build.VERSION_CODES.CINNAMON_BUN
        const val PERMISSION = Manifest.permission.ACCESS_LOCAL_NETWORK
    }
}
