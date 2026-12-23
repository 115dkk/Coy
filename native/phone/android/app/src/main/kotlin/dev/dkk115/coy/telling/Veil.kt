package dev.dkk115.coy.telling

import android.app.KeyguardManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.PowerManager
import androidx.core.content.ContextCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn

/** Whether the phone is locked, or will be before anybody looks at it. */
class PhoneLock(private val context: Context) {
    private val now = MutableStateFlow(ask())
    val closed: StateFlow<Boolean> = now

    private fun ask() =
        context.getSystemService(KeyguardManager::class.java).isDeviceLocked || !context.getSystemService(PowerManager::class.java).isInteractive

    init {
        val heard =
            object : BroadcastReceiver() {
                override fun onReceive(context: Context, intent: Intent) {
                    // The phone locks a moment after its screen has gone dark. By then the words have to be away.
                    now.value = intent.action != Intent.ACTION_USER_PRESENT
                }
            }
        val what = IntentFilter(Intent.ACTION_SCREEN_OFF).apply { addAction(Intent.ACTION_USER_PRESENT) }
        // Only the system may send these two.
        ContextCompat.registerReceiver(context, heard, what, ContextCompat.RECEIVER_NOT_EXPORTED)
    }
}

/**
 * True while no word of what goes on may stand in a notification: the person has a lock on the app and the phone is locked. Whoever has none
 * decides in the phone's settings what the locked phone shows.
 */
fun veil(lock: StateFlow<Boolean>, phone: StateFlow<Boolean>, scope: CoroutineScope): StateFlow<Boolean> =
    combine(lock, phone) { on, closed -> on && closed }.stateIn(scope, SharingStarted.Eagerly, lock.value && phone.value)
