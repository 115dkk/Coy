package dev.dkk115.coy.store

import android.app.Activity
import android.app.KeyguardManager
import android.content.Context
import android.hardware.biometrics.BiometricManager.Authenticators.BIOMETRIC_WEAK
import android.hardware.biometrics.BiometricManager.Authenticators.DEVICE_CREDENTIAL
import android.hardware.biometrics.BiometricPrompt
import android.os.CancellationSignal

/** Has the phone make sure that its owner holds it. */
interface Gate {
    /** The phone has a lock of its own. */
    fun there(): Boolean

    /** Asks for a fingerprint, a face or the phone's own code. [why] stands over the question. Nothing happens when the answer is no. */
    fun ask(activity: Activity, why: String, onYes: () -> Unit)
}

class PhoneGate(private val context: Context) : Gate {
    override fun there(): Boolean = context.getSystemService(KeyguardManager::class.java).isDeviceSecure

    override fun ask(activity: Activity, why: String, onYes: () -> Unit) {
        val answer =
            object : BiometricPrompt.AuthenticationCallback() {
                override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) = onYes()
            }
        BiometricPrompt
            .Builder(activity)
            .setTitle(why)
            // The phone's code always works: a finger may be wet, and some faces count as weak.
            .setAllowedAuthenticators(BIOMETRIC_WEAK or DEVICE_CREDENTIAL)
            .build()
            .authenticate(CancellationSignal(), activity.mainExecutor, answer)
    }
}
