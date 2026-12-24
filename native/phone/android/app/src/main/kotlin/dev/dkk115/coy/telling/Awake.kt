package dev.dkk115.coy.telling

import android.content.Context
import android.net.wifi.WifiManager
import android.os.Build
import android.os.PowerManager

/**
 * Keeps the phone from falling asleep over a file, and only while bytes move. Without this the processor stops between two packets once the
 * screen is off, and a film takes the whole night.
 *
 * Up to Android 13 the Wi-Fi is asked not to rest as well. From Android 14 on such a lock holds only while the screen is on, where it is not
 * needed.
 */
class Awake(context: Context) {
    private val processor =
        context.getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "coy:files").apply { setReferenceCounted(false) }

    @Suppress("DEPRECATION")
    private val wifi =
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            context
                .getSystemService(
                    WifiManager::class.java,
                ).createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "coy:files")
                .apply { setReferenceCounted(false) }
        } else {
            null
        }

    val held: Boolean get() = processor.isHeld

    /** To be said again within [LEASE_MS] for as long as bytes move: whoever forgets it does not empty the battery. */
    fun hold() {
        processor.acquire(LEASE_MS)
        wifi?.acquire()
    }

    fun release() {
        if (processor.isHeld) processor.release()
        if (wifi?.isHeld == true) wifi.release()
    }

    companion object {
        const val LEASE_MS = 60_000L
    }
}
