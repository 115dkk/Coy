package dev.dkk115.coy.core

import android.content.Context
import android.os.Build
import android.provider.Settings

/** What a computer calls this phone, and in which language it writes numbers for it. */
fun phoneSettings(context: Context, version: String): PhoneSettings = PhoneSettings(
    device = Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME) ?: Build.MODEL,
    appVersion = version,
    locale = context.resources.configuration.locales[0].toLanguageTag(),
)

/**
 * The way to a computer that developers use; that to a computer which was connected is in the [Book]. Each has to keep the threads of the
 * library attached before its first call ([CallbackThreads]).
 */
object Ways {
    /** Over a port of the phone itself, which `adb reverse` lays to a computer. [version] has to be that of the core there. */
    fun loopback(id: String, name: String, port: Int, token: String, version: String, settings: PhoneSettings): Way = { observer ->
        CallbackThreads.keep()
        CoreConnection.overLoopback(CoreRef(id, name), LoopbackEndpoint(port.toUShort(), token, version), settings, observer)
    }
}
