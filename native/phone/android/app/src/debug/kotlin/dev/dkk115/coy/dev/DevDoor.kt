package dev.dkk115.coy.dev

import android.content.Context
import android.content.Intent
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.edit
import dev.dkk115.coy.BuildConfig
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.core.Ways
import dev.dkk115.coy.core.phoneSettings

/** The way in for developers: a core over `adb reverse`. A released app has none of this. */
object DevDoor {
    private const val ID = "dev"

    data class Endpoint(val name: String, val port: Int, val token: String, val version: String)

    private fun kept(context: Context) = context.getSharedPreferences("dev", Context.MODE_PRIVATE)

    fun releases(context: Context) = context.getSharedPreferences("lab", Context.MODE_PRIVATE).getString("releases", null)

    /** The next process reads this before the app looks for the first time. */
    fun releases(context: Context, address: String) {
        context.getSharedPreferences("lab", Context.MODE_PRIVATE).edit(commit = true) { putString("releases", address.ifBlank { null }) }
    }

    fun endpoint(context: Context): Endpoint? = with(kept(context)) {
        getString("token", null)?.let { Endpoint(getString("name", null) ?: "PC", getInt("port", 0), it, getString("version", null).orEmpty()) }
    }

    fun set(app: CoyApp, endpoint: Endpoint?) {
        kept(app).edit {
            clear()
            if (endpoint != null) {
                putString("name", endpoint.name)
                putInt("port", endpoint.port)
                putString("token", endpoint.token)
                putString("version", endpoint.version)
            }
        }
        app.cores.remove(ID)
        connect(app)
    }

    fun connect(app: CoyApp) {
        val to = endpoint(app) ?: return
        app.cores.add(ID, to.name, way = Ways.loopback(ID, to.name, to.port, to.token, to.version, phoneSettings(app, BuildConfig.VERSION_NAME)))
    }

    /** A long press on the first page, or on the name of the computer, opens the page. */
    @Composable
    fun knock(): Modifier {
        val context = LocalContext.current
        return Modifier.pointerInput(Unit) { detectTapGestures(onLongPress = { context.startActivity(Intent(context, DevActivity::class.java)) }) }
    }
}
