package dev.dkk115.coy.ui.page

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.model.PageException
import dev.dkk115.coy.model.PageTrouble
import dev.dkk115.coy.model.browsable
import dev.dkk115.coy.model.localPort
import dev.dkk115.coy.ui.Place
import dev.dkk115.coy.ui.Places

/** An address that [computer] has for itself opens here. On the phone it would lead to the phone. All others go to the browser, as anywhere. */
@Composable
internal fun Links(places: Places, computer: String, content: @Composable () -> Unit) {
    val usual = LocalUriHandler.current
    val here =
        remember(usual, places, computer) {
            object : UriHandler {
                override fun openUri(uri: String) = if (localPort(uri) != null) places.go(Place.Page(computer, uri)) else usual.openUri(uri)
            }
        }
    CompositionLocalProvider(LocalUriHandler provides here, content = content)
}

@Composable
internal fun PageRoute(app: CoyApp, places: Places, place: Place.Page) {
    val computers by app.cores.computers.collectAsStateWithLifecycle()
    val computer = computers.find { it.id == place.computer }
    val activity = LocalActivity.current
    if (computer == null || activity == null || localPort(place.address) == null) {
        LaunchedEffect(place) { places.drop(place) }
        return
    }
    // Where the person was on the computer when the way had to be opened anew.
    var at by rememberSaveable(place) { mutableStateOf(browsable(place.address)) }
    var web by remember(place) { mutableStateOf<Web?>(null) }
    var closed by remember(place) { mutableStateOf<PageTrouble?>(null) }
    var again by remember(place) { mutableIntStateOf(0) }
    var answer by remember { mutableStateOf<((Int, Intent?) -> Unit)?>(null) }
    val files =
        rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { got ->
            answer?.invoke(got.resultCode, got.data)
            answer = null
        }
    val choose: Choose = { wanted, told ->
        answer?.invoke(Activity.RESULT_CANCELED, null)
        answer = told
        try {
            files.launch(wanted)
            true
        } catch (_: ActivityNotFoundException) {
            answer = null
            false
        }
    }
    LaunchedEffect(place, again) {
        closed = null
        val way =
            try {
                app.cores.openPage(computer.id, localPort(at) ?: return@LaunchedEffect)
            } catch (failure: PageException) {
                closed = failure.why
                return@LaunchedEffect
            }
        if (Web.isAble(activity)) {
            web = Web(activity, way, { app.kept.lead(it, computer.id) }, choose).also { it.open(at) }
        } else {
            way.end()
            closed = PageTrouble.OldView
        }
    }
    DisposableEffect(place) {
        onDispose {
            web?.end()
            web = null
        }
    }
    LaunchedEffect(web?.address) { web?.address?.takeIf { localPort(it) != null }?.let { at = it } }
    BackHandler(web?.hasBefore == true && web?.trouble == null) { web?.back() }
    PageScreen(
        PageShown(
            computer = computer.name,
            address = web?.address ?: at,
            title = web?.title,
            loaded = web?.loaded ?: 0f,
            trouble = closed ?: web?.trouble,
            hasOffered = web?.hasOffered == true,
        ),
        PageActions(
            close = { places.drop(place) },
            reload = { web?.reload() },
            again = {
                web?.end()
                web = null
                again++
            },
        ),
    ) {
        // The WebView paints by itself and not through Compose. The bar above it must not be lost to it.
        web?.let { shown -> key(shown) { AndroidView({ shown.view }, Modifier.fillMaxSize().clipToBounds()) } }
    }
}
