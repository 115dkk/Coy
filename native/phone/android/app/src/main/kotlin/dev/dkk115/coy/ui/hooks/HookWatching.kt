package dev.dkk115.coy.ui.hooks

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.FolderAnswer
import dev.dkk115.coy.model.Here
import dev.dkk115.coy.model.HookFailure
import dev.dkk115.coy.model.HookTarget
import dev.dkk115.coy.model.HookView
import kotlinx.coroutines.launch

/**
 * How the hooks stand for [target], asked for as long as the app is in front; null until that is known, and without a target. What was told last
 * stays while it is asked for again. That the computer is away is told beside it, and it is asked again by itself once it is back.
 */
@Composable
internal fun rememberHooks(app: CoyApp, computer: String, target: HookTarget?): HookView? {
    val owner = LocalLifecycleOwner.current
    var view by remember(app, computer, target) { mutableStateOf<HookView?>(null) }
    LaunchedEffect(app, computer, target, owner) {
        if (target == null) return@LaunchedEffect
        owner.repeatOnLifecycle(Lifecycle.State.STARTED) {
            val told = app.cores.watchHooks(computer, target)
            try {
                told.collect { if (it != HookView.Reading && !it.isAway) view = it }
            } finally {
                app.cores.unwatchHooks(computer, target)
            }
        }
    }
    return view
}

private val HookView.isAway: Boolean get() = this is HookView.Failed && (why == HookFailure.Away || why == HookFailure.Unknown)

/**
 * The changes that a person makes to the hooks of a computer. Whether one is on its way, and what the computer refuses, comes with the hooks
 * themselves; what never got there is known only here.
 */
@Stable
internal class HookChanges(private val app: CoyApp, private val computer: String) {
    private val all = mutableStateMapOf<String, HookFailure>()

    /** Why a change was not made: by the name of the hook, the path of the folder, or [ALL]. */
    val failed: Map<String, HookFailure> get() = all

    fun switch(name: String, on: Boolean) = make(name) { app.cores.setHook(computer, name, on) }

    fun all(on: Boolean) = make(ALL) { app.cores.setAllHooks(computer, on) }

    fun answer(path: String, answer: FolderAnswer) = make(path) { app.cores.answerHookFolder(computer, path, answer) }

    /** Nothing is told of it: those that are still new are marked the next time. */
    fun seen(path: String) {
        app.scope.launch { app.cores.markHooksSeen(computer, path) }
    }

    private fun make(what: String, call: suspend () -> HookFailure?) {
        all -= what
        app.scope.launch {
            val why = call()
            if (why != null && why !is HookFailure.Refused) all[what] = why
        }
    }

    companion object {
        /** The switch over all of them. No hook and no folder is called so. */
        const val ALL = "all"
    }
}

/** The question about the hooks of the folder that is worked in [here]; null where nobody has to answer, and while the computer is away. */
@Composable
internal fun rememberHookAsk(app: CoyApp, computer: Computer?, here: Here): HookAsk? {
    val id = computer?.id.orEmpty()
    val target = remember(here) { HookTarget.Card(here) }.takeIf { computer?.hooks == true && here != Here.NewTask(null) }
    val view = rememberHooks(app, id, target)
    val there = computer?.there == true
    // What did not get there is no news any more once the computer is back.
    val changes = remember(app, id, here, there) { HookChanges(app, id) }
    val card = (view as? HookView.Card)?.card
    if (card == null || !there) return null
    return HookAsk(card, changes.failed[card.path]) { changes.answer(card.path, if (it) FolderAnswer.Yes else FolderAnswer.No) }
}
