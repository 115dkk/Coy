package dev.dkk115.coy.ui.hooks

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalResources
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.R
import dev.dkk115.coy.core.RefusedException
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.HookFailure
import dev.dkk115.coy.model.HookOwner
import dev.dkk115.coy.model.HookPage
import dev.dkk115.coy.model.HookTarget
import dev.dkk115.coy.model.HookView
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.SettingKind
import dev.dkk115.coy.model.SettingsAnswer
import dev.dkk115.coy.store.LastTalk
import dev.dkk115.coy.store.talkFor
import dev.dkk115.coy.ui.Place
import dev.dkk115.coy.ui.Places
import dev.dkk115.coy.ui.parts.linkWords
import dev.dkk115.coy.ui.parts.rememberNow
import dev.dkk115.coy.ui.settings.settings
import dev.dkk115.coy.ui.task.Folders
import dev.dkk115.coy.words.text
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** The project of the conversation that the person has just come from, to begin with. */
internal fun projectFor(computer: Computer, talks: List<LastTalk>, now: Long): String? =
    talkFor(computer, talks, now)?.let { ref -> computer.sessions.find { it.ref == ref }?.folder }

/** The new hooks of a project that were on the screen. Once all of them were, whoever leaves the page has seen them. */
internal class Seen {
    private val names = HashSet<String>()

    /** What stands there now. */
    var page: HookPage? = null

    fun add(names: Set<String>) {
        this.names += names
    }

    /** The folder whose hooks are new no more; null while there are none, or some that nobody has scrolled to. */
    fun folder(): String? {
        val new = page?.groups.orEmpty().flatMap { it.rows }.filter { it.isNew }
        return page?.folder?.path?.takeIf { new.isNotEmpty() && new.all { it.name in names } }
    }
}

/** The projects of a computer, asked for when somebody is about to choose one. */
@Stable
internal class ProjectChoice(private val app: CoyApp, private val computer: String, private val scope: CoroutineScope) {
    var folders by mutableStateOf<Folders>(Folders.Reading)
        private set

    fun ask() {
        // Those that are known stay there while they are read anew: one may have come since.
        if (folders !is Folders.Known) folders = Folders.Reading
        scope.launch {
            folders =
                try {
                    Folders.Known(app.cores.folders(computer))
                } catch (_: RefusedException) {
                    folders as? Folders.Known ?: Folders.Failed
                }
        }
    }
}

@Composable
internal fun rememberProjectChoice(app: CoyApp, computer: String): ProjectChoice {
    val scope = rememberCoroutineScope()
    return remember(app, computer) { ProjectChoice(app, computer, scope) }
}

/** What the agents are called, by the ids that the hooks name them with. It is asked for only where one is named. */
@Composable
private fun rememberAgents(app: CoyApp, computer: String, asks: Boolean): Map<String, String> {
    val resources = LocalResources.current
    val names by produceState(emptyMap(), app, computer, asks) {
        val page = if (asks) (app.cores.settings(computer, AGENTS) as? SettingsAnswer.There)?.page else null
        if (page != null) {
            value =
                page.settings
                    .mapNotNull { one ->
                        (one.kind as? SettingKind.Further)?.let { it.page.removePrefix("$AGENTS/") to resources.text(one.title) }
                    }.toMap()
        }
    }
    val head = text(R.string.agent_head)
    // The one that the person talks with is in no list of them.
    return remember(names, head) { names + (HEAD to head) }
}

private const val AGENTS = "agents"
private const val HEAD = "lead"

@Composable
internal fun HooksRoute(app: CoyApp, places: Places, place: Place.Hooks) {
    val id = place.computer
    val computers by app.cores.computers.collectAsStateWithLifecycle()
    val computer = computers.find { it.id == id }
    if (computer == null) {
        LaunchedEffect(place) { places.drop(place) }
        return
    }
    val resources = LocalResources.current
    val now = rememberNow(everyMs = 10_000)
    var project by rememberSaveable(id) { mutableStateOf(projectFor(computer, app.lastTalks.all(), now)) }
    val view = rememberHooks(app, id, remember(project) { HookTarget.Page(project) }.takeIf { computer.hooks })
    val read = (view as? HookView.Page)?.page
    // What is not of the project stays where it is while another one is read.
    val before = remember(id) { arrayOfNulls<HookPage>(1) }
    SideEffect { if (read != null) before[0] = read }
    val page = read ?: before[0]?.run { copy(groups = groups.filter { it.owner !is HookOwner.Project }, folder = null) }
    val seen = remember(id, project) { Seen() }
    SideEffect { seen.page = read }
    val online = computer.link is Link.Online
    val changes = remember(app, id, online) { HookChanges(app, id) }
    DisposableEffect(seen) { onDispose { seen.folder()?.let(changes::seen) } }
    val choice = rememberProjectChoice(app, id)
    val limited = page?.groups.orEmpty().any { group -> group.rows.any { !it.agents.isNullOrEmpty() } }
    HooksScreen(
        HooksShown(
            computer.name,
            page.takeIf { computer.hooks },
            if (computer.hooks) (view as? HookView.Failed)?.why else HookFailure.OldComputer,
            project,
            read != null,
            choice.folders,
            rememberAgents(app, id, online && limited),
            changes.failed,
            remember(computer, now, resources) { resources.linkWords(computer, now) },
        ),
        remember(app, places, id, project, changes, choice, seen, online) {
            HooksActions(
                back = places::back,
                again = { if (online) app.cores.readHooksAgain(id, HookTarget.Page(project)) else app.cores.again(id) },
                all = changes::all,
                switch = changes::switch,
                answer = changes::answer,
                project = { project = it },
                folders = choice::ask,
                seen = seen::add,
            )
        },
    )
}
