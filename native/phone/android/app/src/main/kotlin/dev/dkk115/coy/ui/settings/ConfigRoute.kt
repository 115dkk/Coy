package dev.dkk115.coy.ui.settings

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalResources
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.R
import dev.dkk115.coy.core.RefusedException
import dev.dkk115.coy.model.HookTarget
import dev.dkk115.coy.model.HookView
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.ModelGroup
import dev.dkk115.coy.model.SettingKind
import dev.dkk115.coy.ui.Place
import dev.dkk115.coy.ui.Places
import dev.dkk115.coy.ui.hooks.rememberHooks
import dev.dkk115.coy.ui.parts.linkWords
import dev.dkk115.coy.ui.parts.rememberNow
import dev.dkk115.coy.words.standing
import dev.dkk115.coy.words.text

/** A page of what is set on a computer itself (docs/adr/0042). */
@Composable
internal fun ConfigRoute(app: CoyApp, places: Places, place: Place.Config) {
    val (id, page) = place
    val computers by app.cores.computers.collectAsStateWithLifecycle()
    val resources = LocalResources.current
    val now = rememberNow(everyMs = 10_000)
    val computer = computers.find { it.id == id }
    if (computer == null) {
        LaunchedEffect(place) { places.drop(place) }
        return
    }
    val configs = app.configs
    val state by remember(place) { configs.state(id, page) }.collectAsStateWithLifecycle()
    val online = computer.link is Link.Online
    // Somebody may have been at the computer, or on the page after this one.
    LifecycleResumeEffect(place, online) {
        if (online) configs.read(id, page)
        onPauseOrDispose {}
    }
    val asksForOne = (state as? ConfigState.There)?.page?.settings.orEmpty().any { it.kind is SettingKind.AModel }
    val models by produceState<List<ModelGroup>?>(null, place, online, asksForOne) {
        if (online && asksForOne) {
            value =
                try {
                    app.cores.models(id)
                } catch (_: RefusedException) {
                    value.orEmpty()
                }
        }
    }
    // The first page leads to the hooks too, and says how they stand.
    val hooks = rememberHooks(app, id, HookTarget.Page().takeIf { page.isEmpty() && computer.hooks })
    val stand = (hooks as? HookView.Page)?.page
    val shown =
        remember(state, page, computer.hooks, stand, resources) {
            if (page.isEmpty() && computer.hooks) state.withHooks(resources.text(R.string.hooks), stand?.let(resources::standing)) else state
        }
    ConfigScreen(
        shown,
        remember(place, resources) { configs.title(id, page)?.let(resources::text) },
        computer.name,
        models,
        ConfigActions(
            back = places::back,
            open = { further ->
                if (page.isEmpty() && further == HOOKS) {
                    places.go(Place.Hooks(id))
                } else {
                    configs.opens(id, further)
                    places.go(Place.Config(id, further))
                }
            },
            change = { setting, change -> configs.change(id, page, setting, change) { places.moved(place, Place.Config(id, it)) } },
            again = { if (online) configs.read(id, page) else app.cores.again(id) },
        ),
        link = remember(computer, now, resources) { resources.linkWords(computer, now) },
    )
}
