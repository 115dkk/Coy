package dev.dkk115.coy.core

import android.security.KeyStoreException
import android.security.keystore.KeyPermanentlyInvalidatedException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.util.ReflectionHelpers
import org.robolectric.util.ReflectionHelpers.ClassParameter
import java.security.KeyFactory
import java.security.KeyPairGenerator
import java.security.ProviderException
import java.security.Signature
import java.security.UnrecoverableKeyException
import java.security.spec.ECGenParameterSpec
import java.security.spec.X509EncodedKeySpec

/** A shelf in memory, with whatever trouble a test wants. */
class PlainShelf : KeyShelf {
    var pair: KeyShelf.Pair? = null
    var trouble: Exception? = null
    var made = 0

    override fun read(): KeyShelf.Pair? {
        trouble?.let { throw it }
        return pair
    }

    override fun make(): KeyShelf.Pair {
        trouble = null
        made++
        val new = KeyPairGenerator.getInstance("EC").apply { initialize(ECGenParameterSpec("secp256r1")) }.generateKeyPair()
        return KeyShelf.Pair(new.public, new.private).also { pair = it }
    }
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37])
class PhoneKeyTest {
    private val shelf = PlainShelf()
    private val key = PhoneKey(shelf)

    private fun why(call: () -> Unit) = assertThrows(KeyFailure.Failed::class.java) { call() }.why

    private fun said(code: Int): Exception = ReflectionHelpers.callConstructor(
        KeyStoreException::class.java,
        ClassParameter.from(Int::class.java, code),
        ClassParameter.from(String::class.java, "x"),
    )

    @Test
    fun `signs what the computers check`() {
        key.ready()
        val public = key.publicKey()
        // The library takes exactly the one form that has the curve named and both coordinates.
        assertEquals(91, public.size)
        val message = "hello".toByteArray()
        val check = Signature.getInstance("SHA256withECDSA")
        check.initVerify(KeyFactory.getInstance("EC").generatePublic(X509EncodedKeySpec(public)))
        check.update(message)
        assertTrue(check.verify(key.sign(message)))
    }

    @Test
    fun `is made once, by the first pairing`() {
        assertNull("nobody made one before", key.mark())
        assertTrue(PhoneKey.isGone(why { key.publicKey() }))
        assertEquals(0, shelf.made)
        val mark = key.ready()
        assertEquals(mark, key.ready())
        assertEquals(mark, key.mark())
        assertEquals(1, shelf.made)
    }

    @Test
    fun `is lost only when Android says so`() {
        key.ready()
        for (lost in listOf(KeyPermanentlyInvalidatedException(), UnrecoverableKeyException().apply { initCause(said(CORRUPTED)) })) {
            shelf.trouble = lost
            assertTrue("$lost", PhoneKey.isGone(why { key.sign(ByteArray(3)) }))
        }
        for (passing in listOf(ProviderException("binder died"), UnrecoverableKeyException().apply { initCause(said(SYSTEM)) })) {
            shelf.trouble = passing
            assertFalse("$passing", PhoneKey.isGone(why { key.sign(ByteArray(3)) }))
            why { key.ready() }
            assertEquals("a key that is only out of order is not replaced: the computers know it", 1, shelf.made)
        }
    }

    @Test
    fun `a lost one is replaced by the next pairing, and can be told from it`() {
        val before = key.ready()
        shelf.trouble = KeyPermanentlyInvalidatedException()
        assertNull(key.mark())
        assertNotEquals(before, key.ready())
        assertEquals(2, shelf.made)
    }

    private companion object {
        const val CORRUPTED = KeyStoreException.ERROR_KEY_CORRUPTED
        const val SYSTEM = KeyStoreException.ERROR_INTERNAL_SYSTEM_ERROR
    }
}
