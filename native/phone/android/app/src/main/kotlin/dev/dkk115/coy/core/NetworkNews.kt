package dev.dkk115.coy.core

import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import dev.dkk115.coy.model.Net

/**
 * Hears from the phone what it is connected over. [told]: what that costs, as soon as it is another thing. It comes before [changed], after which
 * everything goes on over the new network: a film would begin to go over mobile data otherwise before anybody has said that it may not.
 * [reaches]: something can be reached over it by now, which may be some seconds later.
 */
class NetworkNews(private val told: (Net) -> Unit, private val changed: () -> Unit, private val reaches: () -> Unit) :
    ConnectivityManager.NetworkCallback() {
    private var over: Network? = null
    private var valid = false

    /** The phone says this of a new network right after its name, which alone says nothing. */
    override fun onCapabilitiesChanged(network: Network, networkCapabilities: NetworkCapabilities) {
        told(netOf(networkCapabilities))
        if (network != over) {
            over = network
            valid = false
            changed()
        }
        val now = networkCapabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED)
        if (now && !valid) reaches()
        valid = now
    }

    override fun onLost(network: Network) {
        over = null
        told(Net.None)
        changed()
    }
}

/** Mobile data counts by the byte also where somebody pays for as much as they like: the person decides. */
fun netOf(what: NetworkCapabilities?): Net = when {
    what == null -> Net.None
    what.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) || !what.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED) -> Net.Metered
    else -> Net.Free
}
