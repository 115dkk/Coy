package dev.dkk115.coy.ui.side

import android.content.res.Resources
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalResources
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.R
import dev.dkk115.coy.core.RefusedException
import dev.dkk115.coy.model.ModelChoice
import dev.dkk115.coy.model.ModelsRead
import dev.dkk115.coy.model.Reading
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.SideCells
import dev.dkk115.coy.model.SideChat
import dev.dkk115.coy.model.SideTrouble
import dev.dkk115.coy.model.SideWhy
import dev.dkk115.coy.store.add
import dev.dkk115.coy.store.take
import dev.dkk115.coy.ui.Place
import dev.dkk115.coy.ui.Places
import dev.dkk115.coy.ui.asksOf
import dev.dkk115.coy.ui.parts.ModelActions
import dev.dkk115.coy.ui.parts.ModelField
import dev.dkk115.coy.ui.titleOf
import dev.dkk115.coy.words.text
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

/** What the person does with the side chat of [ref], and knows how that goes. */
@Stable
private class Beside(private val app: CoyApp, private val ref: SessionRef) {
    /** Stopping or clearing did not work. */
    var refused by mutableStateOf<SideTrouble?>(null)
        private set

    /** The computer is being told of another model, or did not take it. */
    var going by mutableStateOf(false)
        private set
    var unset by mutableStateOf(false)
        private set

    /** The person has stopped a question that the computer has not taken yet. */
    private var stops by mutableStateOf(false)

    fun ask(question: String) {
        refused = null
        stops = false
        app.cores.askBeside(ref, question)
    }

    fun stop(chat: SideChat) {
        if (chat.sending != null) stops = true else change { app.cores.stopSideChat(ref) }
    }

    /** The question is taken, or has come back. */
    fun settled(chat: SideChat) {
        if (!stops || chat.sending != null) return
        stops = false
        if (chat.isAnswering) stop(chat)
    }

    fun clear() = change { app.cores.clearSideChat(ref) }

    fun read() {
        refused = null
    }

    fun look() {
        unset = false
        app.models.look(ref.computer)
    }

    fun choose(choice: ModelChoice?, done: () -> Unit) {
        if (going) return
        going = true
        unset = false
        app.scope.launch {
            unset = told { app.cores.chooseSideModel(ref.computer, choice) } != null
            going = false
            if (!unset) done()
        }
    }

    private fun change(call: suspend () -> SideTrouble?) {
        refused = null
        app.scope.launch { refused = told(call) }
    }

    private suspend fun told(call: suspend () -> SideTrouble?): SideTrouble? = try {
        call()
    } catch (_: RefusedException) {
        SideTrouble(SideWhy.Unreachable)
    }
}

/** An agent of another program that works as a model cannot do without its tools, and none are given to it here. */
private fun ModelsRead.forAnswers(): ModelsRead = if (this is ModelsRead.Known) ModelsRead.Known(all.filter { !it.provider.startsWith("acp-") }) else this

/** Coy's own choice with the model that it is, while that is known. */
private fun Resources.byCoy(chat: SideChat): String {
    val now = chat.answers?.takeIf { chat.chosen == null } ?: return text(R.string.side_by_coy)
    return text(R.string.side_by_coy_now, now.name)
}

/** The choice of who answers, among [models]. */
internal fun Resources.whoAnswers(chat: SideChat, models: ModelsRead, going: Boolean = false, refused: Boolean = false): ModelField =
    ModelField(models.forAnswers(), chat.chosen?.choice, going = going, refused = refused, byCoy = byCoy(chat), about = about(chat))

/** What the choice holds for. One that was chosen may have no sign-in any more: then Coy's steps in. */
private fun Resources.about(chat: SideChat): List<String> {
    val (chosen, answers) = chat.chosen to chat.answers
    val stepsIn = chosen != null && answers != null && chosen.choice != answers.choice
    return listOfNotNull(text(R.string.side_model_about), if (stepsIn) text(R.string.side_model_gone, chosen.name, answers.name) else null)
}

@Composable
internal fun SideRoute(app: CoyApp, places: Places, ref: SessionRef) {
    // The conversation tells what the agent does meanwhile.
    DisposableEffect(ref) {
        app.cores.follow(ref)
        onDispose { app.cores.leave(ref) }
    }
    // What the next question sends is asked for again and again: only while somebody sees it.
    LifecycleStartEffect(ref) {
        app.cores.watchSideChat(ref)
        onStopOrDispose { app.cores.unwatchSideChat(ref) }
    }
    val read =
        remember(ref) {
            val cells = SideCells()
            app.cores.sideChat(ref).map { it to cells.of(it) }.flowOn(app.making)
        }
    val told by read.collectAsStateWithLifecycle(null)
    val conversation by app.cores.conversation(ref).collectAsStateWithLifecycle()
    val computers by app.cores.computers.collectAsStateWithLifecycle()
    val fates by app.cores.fates.collectAsStateWithLifecycle()
    val models by app.models.all.collectAsStateWithLifecycle()
    val resources = LocalResources.current
    val beside = remember(ref) { Beside(app, ref) }
    val chat = told?.first ?: SideChat()
    LaunchedEffect(chat) { beside.settled(chat) }
    val computer = computers.find { it.id == ref.computer }
    val session = computer?.sessions?.find { it.ref == ref }
    val asks = remember(computer?.answerable, fates) { computer.asksOf(ref, session, fates) }
    val shown =
        SideShown(
            title = resources.titleOf(conversation, session),
            computer = computer,
            chat = chat,
            cells = told?.second.orEmpty(),
            task = remember(conversation, session, asks) { taskNow(conversation, session, asks) },
            model = resources.whoAnswers(chat, models[ref.computer]?.models ?: ModelsRead.Reading, beside.going, beside.unset),
            refused = beside.refused,
            gone = conversation.state == Reading.Gone,
        )
    val field = remember(ref) { app.drafts.sideChat(ref) }
    val actions =
        remember(app, places, ref, beside, field) {
            SideActions(
                back = places::back,
                send = { beside.ask(field.take().trim()) },
                ask = beside::ask,
                stop = { beside.stop(app.cores.sideChat(ref).value) },
                put = {
                    app.drafts.message(ref).add(it)
                    places.backTo(Place.Talk(ref))
                },
                clear = beside::clear,
                model =
                    ModelActions(beside::look, { choice, done ->
                        // The same once more would only make the next question a new one for the provider.
                        if (choice == app.cores.sideChat(ref).value.chosen?.choice) done() else beside.choose(choice, done)
                    }),
                request = { places.go(Place.Asked(it)) },
                again = { app.cores.readSideChatAgain(ref) },
                read = beside::read,
            )
        }
    SideScreen(shown, field, actions)
}
