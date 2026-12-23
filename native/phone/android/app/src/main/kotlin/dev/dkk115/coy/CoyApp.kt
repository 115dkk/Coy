package dev.dkk115.coy

import android.app.Application
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.util.Log
import dev.dkk115.coy.core.Book
import dev.dkk115.coy.core.Cores
import dev.dkk115.coy.core.LocalNetwork
import dev.dkk115.coy.core.Pairer
import dev.dkk115.coy.core.PhoneKey
import dev.dkk115.coy.core.RustBook
import dev.dkk115.coy.core.phoneSettings
import dev.dkk115.coy.dev.DevDoor
import dev.dkk115.coy.store.Computers
import dev.dkk115.coy.store.Drafts
import dev.dkk115.coy.store.Gate
import dev.dkk115.coy.store.Lock
import dev.dkk115.coy.store.Looks
import dev.dkk115.coy.store.Outbox
import dev.dkk115.coy.store.PhoneGate
import dev.dkk115.coy.store.Remembered
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

/** What lives as long as the app does: the connections, and what the person has typed and sent. */
open class CoyApp : Application() {
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val note = { words: String -> Unit.also { Log.w("Coy", words) } }
    val network by lazy { LocalNetwork(this) }
    val cores by lazy { Cores(scope, note, { network.allowed.value }) }
    private val connections by lazy { book() }
    val computers by lazy { Computers(connections, cores, getSharedPreferences("computers", MODE_PRIVATE), scope, Remembered(filesDir.resolve("known")), note) }
    val pairer by lazy { Pairer(connections, scope, { network.allowed.value }, note, computers::paired) }
    val drafts by lazy { Drafts(filesDir.resolve("drafts"), scope) }
    val outbox by lazy { Outbox(filesDir.resolve("outbox.json"), cores, scope) }
    val looks by lazy { Looks(this) }
    val gate by lazy { gate() }
    val lock by lazy { Lock(getSharedPreferences("lock", MODE_PRIVATE), gate::there) }

    /** The tests have one without the Rust library. */
    protected open fun book(): Book = RustBook.of(this, PhoneKey()) { phoneSettings(this, BuildConfig.VERSION_NAME) }

    protected open fun gate(): Gate = PhoneGate(this)

    /** Forgets a computer and everything that is on this phone because of it. */
    fun remove(computer: String) {
        computers.remove(computer)
        drafts.forget(computer)
        outbox.forget(computer)
    }

    override fun onCreate() {
        super.onCreate()
        cores.onGivenBack = { ref, text -> scope.launch { drafts.giveBack(ref, text) } }
        computers.start()
        DevDoor.connect(this)
        scope.launch {
            network.allowed.collect { yes ->
                cores.wake()
                if (yes) pairer.networkAllowed()
            }
        }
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
