package dev.dkk115.coy.core

import android.os.Build
import android.security.KeyStoreException
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import java.security.GeneralSecurityException
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.MessageDigest
import java.security.PrivateKey
import java.security.ProviderException
import java.security.PublicKey
import java.security.Signature
import java.security.spec.ECGenParameterSpec

/** Where the key of this phone is kept. */
interface KeyShelf {
    class Pair(val public: PublicKey, val private: PrivateKey)

    /** Null when there is none. */
    fun read(): Pair?

    /** Makes a new one in the place of what is there. */
    fun make(): Pair
}

/**
 * The key by which the computers know this phone. The computers let in whoever signs with it, so it never leaves the Keystore, and this
 * app is the only one that may ask for a signature.
 *
 * It asks for no fingerprint and works while the phone is locked: the connection has to come back by itself in a pocket. Whoever wants the
 * app itself closed has its lock.
 */
class PhoneKey(private val shelf: KeyShelf = AndroidShelf()) : KeystoreSigner {
    /** P-256, as SubjectPublicKeyInfo in DER. */
    override fun publicKey(): ByteArray = asking { (shelf.read() ?: throw Gone()).public.encoded }

    override fun sign(message: ByteArray): ByteArray = asking {
        val key = shelf.read() ?: throw Gone()
        Signature.getInstance("SHA256withECDSA").run {
            initSign(key.private)
            update(message)
            sign()
        }
    }

    /** Makes the key when there is none, or one that is lost for good: a pairing begins. Answers its [mark]. */
    fun ready(): String {
        val there =
            try {
                asking { shelf.read() }
            } catch (failure: KeyFailure.Failed) {
                if (!failure.isGone()) throw failure
                null
            }
        return asking { markOf((there ?: shelf.make()).public) }
    }

    /**
     * Tells this key from another one that was here before it. The computers that were connected with that one do not know this one. Null when
     * there is no key.
     */
    fun mark(): String? = try {
        asking { shelf.read()?.let { markOf(it.public) } }
    } catch (failure: KeyFailure.Failed) {
        if (failure.isGone()) null else throw failure
    }

    private fun markOf(key: PublicKey) = MessageDigest.getInstance("SHA-256").digest(key.encoded).joinToString("") { "%02x".format(it) }

    private class Gone : GeneralSecurityException("there is no key")

    private inline fun <T> asking(call: () -> T): T = try {
        call()
    } catch (failure: GeneralSecurityException) {
        throw told(failure)
    } catch (failure: ProviderException) {
        // The Keystore is a process of its own, and Android reports most of its troubles by this unchecked one.
        throw told(failure)
    }

    private fun told(failure: Exception): KeyFailure.Failed {
        val lost = generateSequence<Throwable>(failure) { it.cause }.any { it is Gone || it is KeyPermanentlyInvalidatedException || it.saysGone() }
        return KeyFailure.Failed("${if (lost) GONE else BUSY}: $failure").apply { initCause(failure) }
    }

    /** Before Android 13 nobody says so much: what cannot be read is taken for a trouble that passes. */
    private fun Throwable.saysGone() = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
        this is KeyStoreException &&
        (numericErrorCode == KeyStoreException.ERROR_KEY_DOES_NOT_EXIST || numericErrorCode == KeyStoreException.ERROR_KEY_CORRUPTED)

    companion object {
        /** The library hands on what a signer said as text alone, so the text has to tell the two apart. */
        const val GONE = "coy-key-gone"
        private const val BUSY = "coy-key-busy"

        /** Whether [why], which came back from the library, says that the key is lost and all pairings with it. */
        fun isGone(why: String): Boolean = GONE in why

        private fun KeyFailure.Failed.isGone() = isGone(why)
    }
}

/** Android's Keystore, in the secure part of the phone's processor where there is one. */
private class AndroidShelf : KeyShelf {
    private val keys by lazy { KeyStore.getInstance(STORE).apply { load(null) } }

    override fun read(): KeyShelf.Pair? {
        val private = keys.getKey(NAME, null) as PrivateKey? ?: return null
        val public = keys.getCertificate(NAME)?.publicKey ?: return null
        return KeyShelf.Pair(public, private)
    }

    override fun make(): KeyShelf.Pair {
        // Not in the separate chip that some phones have (StrongBox): it takes a good part of a second for each signature, and every
        // address of a computer that is tried asks for one.
        val what =
            KeyGenParameterSpec
                .Builder(NAME, KeyProperties.PURPOSE_SIGN)
                .setAlgorithmParameterSpec(ECGenParameterSpec("secp256r1"))
                .setDigests(KeyProperties.DIGEST_SHA256)
                .build()
        val made = KeyPairGenerator.getInstance(KeyProperties.KEY_ALGORITHM_EC, STORE).apply { initialize(what) }.generateKeyPair()
        return KeyShelf.Pair(made.public, made.private)
    }

    private companion object {
        const val STORE = "AndroidKeyStore"
        const val NAME = "coy-phone"
    }
}
