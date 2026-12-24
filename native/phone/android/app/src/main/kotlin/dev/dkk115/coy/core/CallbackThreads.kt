package dev.dkk115.coy.core

import com.sun.jna.Callback
import com.sun.jna.CallbackThreadInitializer
import com.sun.jna.Native

/**
 * Keeps the library's own threads attached to the Java machine once they have called into it.
 *
 * JNA detaches a native thread after each call unless it is told not to. A conversation that streams calls some thirty times a second,
 * and a thread that is detached while Kotlin is still on its stack takes the whole app down.
 */
internal object CallbackThreads {
    private val stay = CallbackThreadInitializer(true, false, "coy-core")

    private val kept: Unit by lazy {
        val observer = uniffiCallbackInterfacePhoneObserver.vtable
        val signer = uniffiCallbackInterfaceKeystoreSigner.vtable
        val drawer = uniffiCallbackInterfaceFileDrawer.vtable
        val files = uniffiCallbackInterfaceFilesObserver.vtable
        val callbacks: List<Callback?> =
            listOf(
                observer.uniffiFree,
                observer.uniffiClone,
                observer.updated,
                signer.uniffiFree,
                signer.uniffiClone,
                signer.publicKey,
                signer.sign,
                drawer.uniffiFree,
                drawer.uniffiClone,
                drawer.create,
                drawer.open,
                drawer.land,
                drawer.discard,
                drawer.keep,
                drawer.source,
                files.uniffiFree,
                files.uniffiClone,
                files.updated,
            )
        callbacks.filterNotNull().forEach { Native.setCallbackThreadInitializer(it, stay) }
    }

    /** Has to come before the first call into the library. */
    fun keep() = kept
}
