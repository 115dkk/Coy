package dev.dkk115.coy

import android.app.Application
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.util.Log
import androidx.core.content.edit
import dev.dkk115.coy.core.Book
import dev.dkk115.coy.core.Cores
import dev.dkk115.coy.core.LocalNetwork
import dev.dkk115.coy.core.Pairer
import dev.dkk115.coy.core.Pairing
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
import dev.dkk115.coy.telling.GIVE_UP_MS
import dev.dkk115.coy.telling.Looking
import dev.dkk115.coy.telling.Notifications
import dev.dkk115.coy.telling.PhoneLock
import dev.dkk115.coy.telling.Stay
import dev.dkk115.coy.telling.StayService
import dev.dkk115.coy.telling.Teller
import dev.dkk115.coy.telling.stayFor
import dev.dkk115.coy.telling.veil
import dev.dkk115.coy.ui.Place
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlin.time.Duration.Companion.minutes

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

    /** What the person looks at; null while the app is not in sight or is locked. */
    val looking = MutableStateFlow<Looking?>(null)

    /** The app is in front, locked or not. */
    private val inSight = MutableStateFlow(false)

    /** Where a notification leads, until the app has gone there. */
    val going = MutableStateFlow<Place?>(null)

    private val staying by lazy { getSharedPreferences("staying", MODE_PRIVATE) }
    private val always by lazy { MutableStateFlow(staying.getBoolean("always", false)) }

    /** The person wants to stay connected, whether anything goes on or not. */
    val keepsConnected: StateFlow<Boolean> get() = always

    private val veiled by lazy { veil(lock.on, PhoneLock(this).closed, scope) }
    val notifications by lazy { Notifications(this, { lock.on.value }, { veiled.value }) }
    val teller by lazy { Teller(cores, notifications, looking, veiled, scope) }

    /** What the connections are held for while the app is not in sight. */
    val stay: StateFlow<Stay?> by lazy {
        combine(
            combine(cores.computers, cores.fates, outbox.all, pairer.state) { _, _, _, _ -> },
            combine(always, inSight, minutes(), ::Triple),
        ) { _, _ -> stayNow() }
            .stateIn(scope, SharingStarted.Eagerly, null)
    }

    /** A computer that has been away for some time is not waited for any more, and nothing but the clock says so. */
    private fun minutes() = flow {
        while (true) {
            emit(Unit)
            delay(1.minutes)
        }
    }

    private fun stayNow() = stayFor(
        cores.computers.value,
        outbox.all.value,
        deciding = cores.isDeciding(GIVE_UP_MS),
        pairing = pairer.state.value.let { it is Pairing.Comparing || it is Pairing.Reaching },
        always.value,
        inSight.value,
        System.currentTimeMillis(),
    )

    fun keepConnected(on: Boolean) {
        always.value = on
        staying.edit { putBoolean("always", on) }
        stayConnected()
    }

    /** Starts to hold the connections when there is something to hold them for. The service ends by itself. */
    fun stayConnected() {
        if (stayNow() != null) StayService.start(this)
    }

    fun came() {
        inSight.value = true
        lock.back()
        network.look()
        cores.wake()
    }

    /** From here on the phone may end the app without another word, or put it to sleep. */
    fun went() {
        drafts.keep()
        computers.keep()
        lock.left()
        inSight.value = false
        stayConnected()
    }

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
        notifications.open()
        computers.start()
        teller.start()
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
