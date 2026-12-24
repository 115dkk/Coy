package dev.dkk115.coy.ui

import android.app.Activity
import android.os.Build
import android.view.WindowManager

/** The list of recent apps shows how an app was left. */
internal fun Activity.hideFromRecents(hide: Boolean) {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        setRecentsScreenshotEnabled(!hide)
    } else {
        // Before that it takes the person's own pictures of the screen away as well.
        window.setFlags(if (hide) WindowManager.LayoutParams.FLAG_SECURE else 0, WindowManager.LayoutParams.FLAG_SECURE)
    }
}
