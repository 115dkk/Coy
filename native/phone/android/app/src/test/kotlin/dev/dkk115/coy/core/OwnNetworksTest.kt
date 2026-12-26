package dev.dkk115.coy.core

import org.junit.Assert.assertEquals
import org.junit.Test

class OwnNetworksTest {
    private fun of(vararg up: Interface, ofAndroid: Set<String> = emptySet()) = OwnNetworks.of(up.toList(), ofAndroid).map { it.address to it.cable }

    @Test
    fun `a network that the phone makes is one that Android does not name`() {
        val home = Interface("wlan0", "192.168.0.12", 24)
        val mobile = Interface("rmnet_data1", "10.33.1.9", 30)
        val cable = Interface("rndis0", "192.168.42.129", 24)
        assertEquals(listOf("192.168.42.129" to true), of(home, mobile, cable, ofAndroid = setOf("wlan0", "rmnet_data1")))
        assertEquals("nothing is made of a network that the app may not see", emptyList<Any>(), of(mobile, Interface("tun0", "10.8.0.2", 24)))
        assertEquals(listOf("192.168.1.1" to true), of(Interface("ncm0", "192.168.1.1", 24)))
    }

    @Test
    fun `a hotspot counts as well, also beside the Wi-Fi that the phone is in`() {
        val home = Interface("wlan0", "192.168.0.12", 24)
        for (name in listOf("swlan0", "wlan1", "ap0", "ap_br_swlan0", "softap0")) {
            assertEquals(name, listOf("192.168.43.1" to false), of(home, Interface(name, "192.168.43.1", 24), ofAndroid = setOf("wlan0")))
        }
    }
}
