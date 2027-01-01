package dev.dkk115.coy.model

import org.junit.Assert.assertEquals
import org.junit.Test

class PageTest {
    @Test
    fun `an address that a computer has for itself is told from all others`() {
        for ((address, port) in listOf(
            "http://localhost:5173" to 5173,
            "http://localhost:5173/a/b?c=d#e" to 5173,
            "http://LOCALHOST" to 80,
            "https://localhost/" to 443,
            "http://app.localhost:3000/" to 3000,
            "http://127.0.0.1:8080/x" to 8080,
            "http://127.3.2.1:9" to 9,
            "http://[::1]:4321/" to 4321,
            "http://0.0.0.0:8000/" to 8000,
            "http://localhost:3000/한글" to 3000,
        )) {
            assertEquals(address, port, localPort(address))
        }
        for (address in listOf(
            "https://example.com",
            "http://localhost.example.com:3000",
            "http://notlocalhost:3000",
            "http://192.168.0.2:3000",
            "http://127.0.0.1.example.com",
            "http://me@localhost:3000",
            "http://localhost:0",
            "http://localhost:70000",
            "ftp://localhost:21",
            "file:///etc/hosts",
            "localhost:3000",
            "mailto:me@localhost",
            "not an address",
            "",
        )) {
            assertEquals(address, null, localPort(address))
        }
    }

    @Test
    fun `an address is given as a browser takes it, and shown without what all have in front`() {
        assertEquals("http://localhost:8000/0.0.0.0", browsable("http://0.0.0.0:8000/0.0.0.0"))
        assertEquals("http://localhost:4321/a", browsable("http://[::1]:4321/a"))
        assertEquals("https://localhost:9", browsable("https://127.3.2.1:9"))
        for (same in listOf("http://localhost:3000/", "http://app.localhost:3000/", "http://127.0.0.1:8080/", "http://192.168.0.2:3000/")) {
            assertEquals(same, browsable(same))
        }
        assertEquals("localhost:3000", shortAddress("http://localhost:3000/"))
        assertEquals("localhost:3000/a?b=c", shortAddress("https://localhost:3000/a?b=c"))
    }
}
