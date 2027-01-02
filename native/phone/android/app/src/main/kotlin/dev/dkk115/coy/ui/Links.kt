package dev.dkk115.coy.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.from
import dev.dkk115.coy.model.localPort

/**
 * What a text of the session [ref] leads to. An address that the computer has for itself and a file there open here: on the phone they would lead
 * to the phone. All others go to the browser, as anywhere. [folder]: where the text itself lies, when it is a file.
 */
@Composable
internal fun Links(app: CoyApp, places: Places, ref: SessionRef, folder: String? = null, content: @Composable () -> Unit) {
    val usual = LocalUriHandler.current
    val here =
        remember(usual, app, places, ref, folder) {
            object : UriHandler {
                override fun openUri(uri: String) {
                    if (localPort(uri) != null) return places.go(Place.Page(ref.computer, uri))
                    val file = app.fileAt(uri) ?: return usual.openUri(uri)
                    val (path, line) = if (folder == null) file else file.from(folder)
                    places.go(Place.File(ref, path, line))
                }
            }
        }
    CompositionLocalProvider(LocalUriHandler provides here, content = content)
}
