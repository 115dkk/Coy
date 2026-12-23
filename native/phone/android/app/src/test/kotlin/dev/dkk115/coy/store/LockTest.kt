package dev.dkk115.coy.store

import android.content.Context
import androidx.test.core.app.ApplicationProvider
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37])
class LockTest {
    private val kept = ApplicationProvider.getApplicationContext<Context>().getSharedPreferences("test-lock", Context.MODE_PRIVATE)
    private var secure = true
    private var time = 5_000L

    private fun lock() = Lock(kept, { secure }) { time }

    private fun Lock.away(ms: Long) {
        left()
        time += ms
        back()
    }

    @Test
    fun `is off until the person wants it, and does not close over them then`() {
        val lock = lock()
        assertFalse(lock.on.value || lock.closed.value)
        lock.away(1_000_000)
        assertFalse(lock.closed.value)
        lock.set(true)
        assertFalse("whoever turned it on is known", lock.closed.value)
    }

    @Test
    fun `closes after a minute away, and with each start of the app`() {
        lock().set(true)
        val lock = lock()
        assertTrue("nothing was shown yet", lock.closed.value)
        lock.opened()
        lock.away(Lock.AWAY_MS - 1)
        assertFalse(lock.closed.value)
        lock.away(Lock.AWAY_MS)
        assertTrue(lock.closed.value)
        lock.away(1)
        assertTrue("going away again does not open it", lock.closed.value)
    }

    @Test
    fun `a phone without a lock of its own shuts nobody out`() {
        lock().set(true)
        secure = false
        val lock = lock()
        assertFalse(lock.closed.value)
        lock.away(1_000_000)
        assertFalse(lock.closed.value)
    }

    @Test
    fun `turned off it is open`() {
        lock().set(true)
        val lock = lock()
        lock.set(false)
        assertFalse(lock.closed.value)
        assertFalse(lock().closed.value)
    }
}
