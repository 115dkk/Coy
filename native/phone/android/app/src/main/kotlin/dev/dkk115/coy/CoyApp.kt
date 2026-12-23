package dev.dkk115.coy

import android.app.Application
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.util.Log
import dev.dkk115.coy.core.Cores
import dev.dkk115.coy.dev.DevDoor
import dev.dkk115.coy.store.Drafts
import dev.dkk115.coy.store.Looks
import dev.dkk115.coy.store.Outbox
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

/** What lives as long as the app does: the connections, and what the person has typed and sent. */
class CoyApp : Application() {
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    val cores by lazy { Cores(scope, note = { Log.w("Coy", it) }) }
    val drafts by lazy { Drafts(filesDir.resolve("drafts"), scope) }
    val outbox by lazy { Outbox(filesDir.resolve("outbox.json"), cores, scope) }
    val looks by lazy { Looks(this) }

    override fun onCreate() {
        super.onCreate()
        cores.onGivenBack = { ref, text -> scope.launch { drafts.giveBack(ref, text) } }
        DevDoor.connect(this)
        followNetwork()
    }

    /** A connection over a network that is gone looks alive for a while. The system knows first. */
    private fun followNetwork() {
        val told =
            object : ConnectivityManager.NetworkCallback() {
                private var over: Network? = null
                private var reaches = false

                override fun onAvailable(network: Network) {
                    if (network == over) return
                    over = network
                    reaches = false
                    scope.launch { cores.networkChanged() }
                }

                override fun onCapabilitiesChanged(network: Network, networkCapabilities: NetworkCapabilities) {
                    // A Wi-Fi is there some seconds before anything can be reached over it.
                    val now = networkCapabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED)
                    if (now && !reaches) scope.launch { cores.wake() }
                    reaches = now
                }

                override fun onLost(network: Network) {
                    over = null
                    scope.launch { cores.networkChanged() }
                }
            }
        getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(told)
    }
}
