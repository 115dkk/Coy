package dev.dkk115.coy.model

import java.net.URI
import java.net.URISyntaxException

/** Why a page of the computer is not shown. */
enum class PageTrouble {
    /** No program listens at the address. */
    Nobody,

    /** The address is one that Coy uses for itself on the computer. */
    Own,

    /** The computer's Coy does not pass on its pages yet. */
    OldComputer,

    /** The phone's own browser part cannot be told which way to take. */
    OldView,

    Away,

    Failed,
}

class PageException(val why: PageTrouble) : Exception(why.name)

/** The port of `localhost` that the address names, or null for one of anywhere else. */
fun localPort(address: String): Int? {
    val uri = uriOf(address) ?: return null
    val usual =
        when (uri.scheme?.lowercase()) {
            "http" -> 80
            "https" -> 443
            else -> return null
        }
    val host = uri.host?.lowercase() ?: return null
    val isLocal = host == "localhost" || host.endsWith(".localhost") || host == "[::1]" || host == "0.0.0.0" || LOOPBACK.matches(host)
    if (!isLocal || uri.userInfo != null) return null
    return if (uri.port == -1) usual else uri.port.takeIf { it in 1..65_535 }
}

/** The address as the phone's browser takes it: a server says that it listens at 0.0.0.0 or [::1], and Android lets an app go to these two names alone. */
fun browsable(address: String): String {
    val host = uriOf(address)?.host ?: return address
    val isKnown = host == "127.0.0.1" || host.lowercase().endsWith("localhost")
    return if (isKnown || localPort(address) == null) address else address.replaceFirst(host, "localhost")
}

/** What a person needs of an address: where it is, without what every page has in front. */
fun shortAddress(address: String): String = address.removePrefix("http://").removePrefix("https://").removeSuffix("/")

private val LOOPBACK = Regex("127(\\.\\d{1,3}){3}")

private fun uriOf(address: String): URI? = try {
    URI(address)
} catch (_: URISyntaxException) {
    null
}
