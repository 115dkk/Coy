package dev.dkk115.coy.ui.find

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.FoundTask
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.folderName
import dev.dkk115.coy.store.Findings
import dev.dkk115.coy.ui.home.Entry
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Fact
import dev.dkk115.coy.ui.parts.Further
import dev.dkk115.coy.ui.parts.GroupName
import dev.dkk115.coy.ui.parts.Hairline
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.TopBar
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.facts
import dev.dkk115.coy.ui.parts.rememberNow
import dev.dkk115.coy.ui.settings.Framed
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.moment
import dev.dkk115.coy.words.text
import java.text.Normalizer
import dev.dkk115.coy.ui.parts.Column as ReadingColumn

@Immutable
data class FindActions(
    val back: () -> Unit = {},
    /** Somebody has begun to type. */
    val list: () -> Unit = {},
    /** Looks for the words in what was said. */
    val ask: (String) -> Unit = {},
    /** Other words are typed than those that were asked for. */
    val forget: () -> Unit = {},
    val more: () -> Unit = {},
    val open: (SessionRef) -> Unit = {},
    /** An archived one comes back before it is opened. */
    val openArchived: (SessionRef) -> Unit = {},
    val bringBack: (SessionRef) -> Unit = {},
)

/** Letters are the same letters whatever their case, and however a keyboard has put them together. */
private fun folded(text: String): String = Normalizer.normalize(text, Normalizer.Form.NFC).lowercase()

/**
 * The tasks that have all of the words [typed] in their titles, the most recent first: of those that the lists of the [computers] hold, and of
 * [every] other that was read. The lists know better how a task is called now.
 */
internal fun byTitle(computers: List<Computer>, every: List<FoundTask>, typed: String): List<FoundTask> {
    val words = folded(typed).split(' ', '\n').filter { it.isNotEmpty() }
    if (words.isEmpty()) return emptyList()
    val listed = computers.flatMap { it.sessions }.map { FoundTask(it.ref, it.title, it.begins, it.folder, it.activeAt, archived = false) }
    return (listed + every)
        .distinctBy { it.ref }
        .filter { one -> folded(one.title).let { title -> words.all(title::contains) } }
        .sortedByDescending { it.activeAt }
}

/**
 * Finds a task again: by its title with every letter, by what was said in it once that is asked for, and what is archived while nothing is
 * typed. The desktop has the same in `session_search.rs`.
 */
@Composable
fun FindScreen(field: TextFieldState, computers: List<Computer>, found: Findings, actions: FindActions, modifier: Modifier = Modifier) {
    val focus = LocalFocusManager.current
    val list = rememberLazyListState()
    val typed = field.text.toString().trim()
    LaunchedEffect(typed) {
        if (typed.isNotEmpty()) actions.list()
        if (found.words != null && found.words != typed) actions.forget()
    }
    val ask = {
        focus.clearFocus()
        actions.ask(typed)
    }
    Column(
        modifier.fillMaxSize().background(Coy.colors.sheet).windowInsetsPadding(WindowInsets.safeDrawing),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        TopBar(text(R.string.find_tasks), text(R.string.back), actions.back)
        Framed(
            field,
            text(R.string.find_tasks),
            text(R.string.find_tasks),
            code = false,
            Modifier.widthIn(max = ReadingColumn).padding(horizontal = Edge).padding(bottom = 10.dp),
            action = ImeAction.Search,
            onDone = ask,
        )
        Hairline()
        val several = computers.size > 1
        val titles = remember(computers, found.every, typed) { byTitle(computers, found.every, typed) }
        LazyColumn(Modifier.fillMaxSize(), list, PaddingValues(bottom = 24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            val name = { id: String -> computers.find { it.id == id }?.name?.takeIf { several } }
            if (typed.isEmpty()) archived(found, name, actions) else said(found, titles, name, ask, actions)
        }
    }
}

private fun SessionRef.key() = "$computer/$session"

private fun LazyListScope.archived(found: Findings, name: (String) -> String?, actions: FindActions) {
    item("archived") { GroupName(text(R.string.archived_tasks), wide()) }
    if (found.archived.isEmpty() && !found.reading && found.shut.isEmpty()) item("none") { Note(text(R.string.archived_none)) }
    items(found.archived, key = { "archived/${it.ref.key()}" }) { FoundEntry(it, name(it.ref.computer), found.kept == it.ref, actions, told = false) }
    silent(found.shut, name, R.string.archived_unread)
    if (found.reading) {
        item("reading") { Waiting() }
    } else if (found.next.isNotEmpty()) {
        item("more") { Act(text(R.string.older_tasks), actions.more, Modifier.padding(top = 8.dp), Look.Bare) }
    }
}

private fun LazyListScope.said(found: Findings, titles: List<FoundTask>, name: (String) -> String?, onAsk: () -> Unit, actions: FindActions) {
    if (titles.isNotEmpty() || found.listing) {
        item("titles") { GroupName(text(R.string.tasks), wide()) }
        items(titles, key = { "title/${it.ref.key()}" }) { FoundEntry(it, name(it.ref.computer), found.kept == it.ref, actions) }
        if (found.listing) item("listing") { Waiting() }
    }
    if (found.words == null) {
        item("ask") { Act(text(R.string.find_said), onAsk, wide().padding(horizontal = Edge).padding(top = 14.dp)) }
        return
    }
    item("said") { GroupName(text(R.string.find_said), wide()) }
    if (found.asking) {
        item("asking") { Waiting() }
        return
    }
    if (found.said.isEmpty() && found.silent.isEmpty()) item("nothing") { Note(text(R.string.find_nothing)) }
    items(found.said, key = { "said/${it.ref.key()}" }) { FoundEntry(it, name(it.ref.computer), found.kept == it.ref, actions) }
    silent(found.silent, name, R.string.find_unavailable)
}

/** The computers that did not answer, by name where there are several. */
private fun LazyListScope.silent(ids: Set<String>, name: (String) -> String?, words: Int) {
    items(ids.toList(), key = { "silent/$it" }) { id -> Note(listOfNotNull(name(id), text(words)).joinToString("\n")) }
}

/** [told]: it is said whether it is archived, which goes without saying among those that all are. */
@Composable
private fun FoundEntry(one: FoundTask, computer: String?, kept: Boolean, actions: FindActions, told: Boolean = true) {
    val colors = Coy.colors
    val resources = LocalResources.current
    val now = rememberNow(everyMs = 30_000)
    val state =
        when {
            kept -> Fact(text(R.string.archive_kept), colors.danger)
            one.archived && told -> Fact(text(R.string.archived), givesWay = false)
            else -> null
        }
    val back = Further(text(R.string.unarchive), Icons.Unarchive) { actions.bringBack(one.ref) }
    Entry(
        one.title.ifEmpty { text(R.string.new_task) }.lineSequence().first(),
        listOfNotNull(state) + facts(computer, one.folder?.let(::folderName)).map { it.copy(givesWay = true) },
        { if (one.archived) actions.openArchived(one.ref) else actions.open(one.ref) },
        Modifier,
        time = resources.moment(one.activeAt, now),
        said = one.passage?.text ?: one.begins.replace('\n', ' '),
        lines = 2,
        further = listOf(back).takeIf { one.archived }.orEmpty(),
    )
}

private fun wide() = Modifier.widthIn(max = ReadingColumn).fillMaxWidth()

@Composable
private fun Note(words: String) = Text(words, wide().padding(horizontal = Edge, vertical = 8.dp), color = Coy.colors.muted, style = Type.body)

@Composable
private fun Waiting() {
    Row(wide().padding(horizontal = Edge, vertical = 12.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        WorkingMark(color = Coy.colors.muted)
        Text(text(R.string.loading), color = Coy.colors.muted, style = Type.body)
    }
}
