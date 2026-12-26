package dev.dkk115.coy.core

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.net.ConnectivityManager
import androidx.core.content.ContextCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import java.net.Inet4Address
import java.net.NetworkInterface

/** An interface of the phone with its IPv4 address. */
data class Interface(val name: String, val address: String, val prefix: Int)

/**
 * The networks that this phone makes itself: USB tethering, or a hotspot (ADR 0043). Android has no word for them among its networks, so they
 * are what is up with a private address and belongs to none of those.
 */
class OwnNetworks(private val context: Context, private val scope: CoroutineScope, private val interfaces: () -> List<Interface> = ::upNow) {
    private val now = MutableStateFlow(emptyList<OwnNetwork>())
    val all: StateFlow<List<OwnNetwork>> = now
    private var looking: Job? = null

    fun follow() {
        // None of these names is in Android's documentation. Where one is missing, the others and each new network have the phone look.
        val told =
            IntentFilter().apply {
                addAction("android.hardware.usb.action.USB_STATE")
                addAction("android.net.conn.TETHER_STATE_CHANGED")
                addAction("android.net.wifi.WIFI_AP_STATE_CHANGED")
            }
        val heard =
            object : BroadcastReceiver() {
                override fun onReceive(context: Context, intent: Intent) = lookSoon()
            }
        ContextCompat.registerReceiver(context, heard, told, ContextCompat.RECEIVER_NOT_EXPORTED)
        lookSoon()
    }

    /** At once, and twice more: the word comes before the network has its address. */
    fun lookSoon() {
        looking?.cancel()
        looking =
            scope.launch {
                for (wait in listOf(0L, 700L, 2_000L)) {
                    delay(wait)
                    now.value = of(interfaces(), ofAndroid())
                }
            }
    }

    @Suppress("DEPRECATION") // The way to ask for all of them at once. What replaces it tells of one after the other.
    private fun ofAndroid(): Set<String> {
        val manager = context.getSystemService(ConnectivityManager::class.java)
        return manager.allNetworks.mapNotNullTo(HashSet()) { manager.getLinkProperties(it)?.interfaceName }
    }

    companion object {
        private val CABLE = Regex("(usb|rndis|ncm)\\d*")
        private val HOTSPOT = Regex("(ap|swlan|wlan|softap|wigig)(_br_\\w+|\\d*)")

        /** [ofAndroid]: the names of the interfaces that lead to a network the phone is in. */
        fun of(up: List<Interface>, ofAndroid: Set<String>): List<OwnNetwork> = up.mapNotNull {
            val cable = CABLE.matches(it.name)
            val own = it.name !in ofAndroid && (cable || HOTSPOT.matches(it.name))
            if (own) OwnNetwork(address = it.address, prefix = it.prefix.toUByte(), cable = cable) else null
        }
    }
}

private fun upNow(): List<Interface> = runCatching {
    NetworkInterface
        .getNetworkInterfaces()
        .asSequence()
        .filter { it.isUp && !it.isLoopback }
        .flatMap { one -> one.interfaceAddresses.map { one.name to it } }
        .filter { (_, it) -> it.address is Inet4Address && it.address.isSiteLocalAddress }
        .map { (name, it) -> Interface(name, it.address.hostAddress.orEmpty(), it.networkPrefixLength.toInt()) }
        .toList()
}.getOrDefault(emptyList())
