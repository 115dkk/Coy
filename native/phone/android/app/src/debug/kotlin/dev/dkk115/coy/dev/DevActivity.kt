package dev.dkk115.coy.dev

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.ui.conversation.Field
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.CoyTheme
import dev.dkk115.coy.ui.theme.Type

/**
 * Connects to a core that `adb reverse tcp:<port> tcp:<port>` has laid here. The values are in the core's `daemon.json` (`core.rpc.port`,
 * `endpoints.session.token`, `core.version`). They can be typed, or handed over:
 *
 *     adb shell am start -n dev.dkk115.coy.debug/dev.dkk115.coy.dev.DevActivity --ei port 41234 --es token … --es version 0.1.0-pre.8
 */
class DevActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val app = application as CoyApp
        // Set this before starting Coy, or restart it after changing the address.
        intent.getStringExtra("releases")?.let {
            DevDoor.releases(app, it)
            if (!intent.hasExtra("token")) return finish()
        }
        val token = intent.getStringExtra("token")
        if (token != null) {
            DevDoor.set(
                app,
                DevDoor.Endpoint(intent.getStringExtra("name") ?: "PC", intent.getIntExtra("port", 0), token, intent.getStringExtra("version").orEmpty()),
            )
            startActivity(packageManager.getLaunchIntentForPackage(packageName))
            return finish()
        }
        setContent {
            CoyTheme {
                Page(DevDoor.endpoint(app)) {
                    DevDoor.set(app, it)
                    finish()
                }
            }
        }
    }

    @Composable
    private fun Page(before: DevDoor.Endpoint?, onDone: (DevDoor.Endpoint?) -> Unit) {
        val name = rememberTextFieldState(before?.name ?: "PC")
        val port = rememberTextFieldState(before?.port?.toString().orEmpty())
        val token = rememberTextFieldState(before?.token.orEmpty())
        val version = rememberTextFieldState(before?.version.orEmpty())
        Column(
            Modifier.fillMaxSize().background(Coy.colors.sheet).safeDrawingPadding().verticalScroll(rememberScrollState()).padding(20.dp),
            Arrangement.spacedBy(12.dp),
        ) {
            Text("Core over adb reverse", style = Type.title)
            listOf("Name" to name, "Port" to port, "Token" to token, "Version" to version).forEach { (hint, field) ->
                Text(hint, color = Coy.colors.muted, style = Type.label)
                Field(field, hint, Modifier.fillMaxWidth().border(1.dp, Coy.colors.border, RoundedCornerShape(12.dp)).padding(12.dp))
            }
            Act("Connect", {
                onDone(
                    DevDoor.Endpoint(
                        name.text.toString(),
                        port.text.toString().trim().toIntOrNull() ?: 0,
                        token.text.toString().trim(),
                        version.text.toString().trim(),
                    ),
                )
            }, Modifier.fillMaxWidth(), Look.Filled)
            if (before != null) Act("Forget", { onDone(null) }, Modifier.fillMaxWidth())
        }
    }
}
