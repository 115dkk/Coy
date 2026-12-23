package dev.dkk115.coy

import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.view.WindowManager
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
            val locks by app.lock.on.collectAsStateWithLifecycle()
            LaunchedEffect(locks) { hideFromRecents(locks) }
            CoyTheme(look) { CoyRoot(app) }
        }
    }

    /** The list of recent apps shows how an app was left. */
    private fun hideFromRecents(hide: Boolean) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            setRecentsScreenshotEnabled(!hide)
        } else {
            // Before that it takes the person's own pictures of the screen away as well.
            window.setFlags(if (hide) WindowManager.LayoutParams.FLAG_SECURE else 0, WindowManager.LayoutParams.FLAG_SECURE)
        }
    }

    override fun onStart() {
        super.onStart()
        app.lock.back()
        app.network.look()
        app.cores.wake()
    }

    override fun onStop() {
        // From here on the system may end the app without another word.
        app.drafts.keep()
        app.computers.keep()
        app.lock.left()
        super.onStop()
    }
}
