package dev.dkk115.coy

import android.graphics.Color
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.dkk115.coy.ui.CoyRoot
import dev.dkk115.coy.ui.theme.CoyTheme
import dev.dkk115.coy.ui.theme.isDark

class MainActivity : ComponentActivity() {
    private val app get() = application as CoyApp

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            val look by app.looks.state.collectAsStateWithLifecycle()
            val dark = look.isDark()
            LaunchedEffect(dark) {
                // The clock and the gesture bar have to be seen on the app's own colours, not on those of the phone.
                val bars = SystemBarStyle.auto(Color.TRANSPARENT, Color.TRANSPARENT) { dark }
                enableEdgeToEdge(bars, bars)
            }
            CoyTheme(look) { CoyRoot(app) }
        }
    }

    override fun onStart() {
        super.onStart()
        app.network.look()
        app.cores.wake()
    }

    override fun onStop() {
        // From here on the system may end the app without another word.
        app.drafts.keep()
        super.onStop()
    }
}
