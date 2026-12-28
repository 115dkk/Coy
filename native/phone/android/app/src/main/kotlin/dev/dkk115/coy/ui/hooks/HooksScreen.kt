package dev.dkk115.coy.ui.hooks

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.mapSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.snapshots.SnapshotStateMap
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.collapse
import androidx.compose.ui.semantics.expand
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.FolderAnswer
import dev.dkk115.coy.model.HookFailure
import dev.dkk115.coy.model.HookFolder
import dev.dkk115.coy.model.HookGroup
import dev.dkk115.coy.model.HookOwner
import dev.dkk115.coy.model.HookPage
import dev.dkk115.coy.model.HookProblem
import dev.dkk115.coy.model.HookQuiet
import dev.dkk115.coy.model.HookRow
import dev.dkk115.coy.model.folderName
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.CARD_CORNER
import dev.dkk115.coy.ui.parts.Card
import dev.dkk115.coy.ui.parts.Chip
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Fact
import dev.dkk115.coy.ui.parts.Facts
import dev.dkk115.coy.ui.parts.FewChoices
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Hairline
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Lines
import dev.dkk115.coy.ui.parts.LinkWords
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.NOT_NOW
import dev.dkk115.coy.ui.parts.Notice
import dev.dkk115.coy.ui.parts.Pressable
import dev.dkk115.coy.ui.parts.Sheet
import dev.dkk115.coy.ui.parts.SwitchLine
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.withoutDisguise
import dev.dkk115.coy.ui.settings.BESIDE_CARDS
import dev.dkk115.coy.ui.settings.Reading
import dev.dkk115.coy.ui.settings.SettingsColumn
import dev.dkk115.coy.ui.settings.SettingsFrame
import dev.dkk115.coy.ui.settings.UNDER_WAY_MS
import dev.dkk115.coy.ui.settings.Unreached
import dev.dkk115.coy.ui.settings.rememberLasting
import dev.dkk115.coy.ui.task.FolderList
import dev.dkk115.coy.ui.task.Folders
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.counted
import dev.dkk115.coy.words.notMade
import dev.dkk115.coy.words.onlyFor
import dev.dkk115.coy.words.text

/** The hooks of a computer, as far as the phone knows them. */
@Immutable
data class HooksShown(
    /** What the computer is called. */
    val computer: String,
    /** Null while they are read for the first time. */
    val page: HookPage? = null,
    /** Why there is no page, or, with one, why nothing is known of the project. */
    val failed: HookFailure? = null,
    /** The folder of the project whose hooks are shown too. */
    val project: String? = null,
    /** The hooks of the project are known, or that it has none. */
    val projectRead: Boolean = true,
    /** The projects that there are. */
    val folders: Folders = Folders.Reading,
    /** What the agents are called, by their ids. */
    val agents: Map<String, String> = emptyMap(),
    /** Why changes did not get to the computer ([HookChanges.failed]). */
    val lost: Map<String, HookFailure> = emptyMap(),
    /** How the computer stands when it is not simply there. */
    val link: LinkWords? = null,
) {
    /** The computer can be told of a change. */
    val there: Boolean get() = link == null || link.trying
}

@Immutable
data class HooksActions(
    val back: () -> Unit = {},
    val again: () -> Unit = {},
    val all: (Boolean) -> Unit = {},
    val switch: (name: String, on: Boolean) -> Unit = { _, _ -> },
    val answer: (path: String, FolderAnswer) -> Unit = { _, _ -> },
    val project: (String?) -> Unit = {},
    /** The person is about to choose a project. */
    val folders: () -> Unit = {},
    /** These hooks were on the screen, by their names. */
    val seen: (Set<String>) -> Unit = {},
)

/**
 * The programs and rules that run by themselves in the conversations of a computer (docs/hooks.md, ADR 0053), each with the switch that stops it.
 * A person comes here because one of them refuses a command, is slow or costs a call each time. What each row says is decided in Rust, for the
 * desktop too.
 */
@Composable
fun HooksScreen(shown: HooksShown, actions: HooksActions, modifier: Modifier = Modifier, list: LazyListState = rememberLazyListState()) {
    // The line under the title says how it stands while it is tried: nothing on the page moves for a moment without a network.
    val link = shown.link
    val under = link?.what?.takeIf { link.trying } ?: shown.computer
    var opened by rememberSaveable { mutableStateOf<String?>(null) }
    var choosing by rememberSaveable { mutableStateOf(false) }
    val folds = rememberFolds()
    SettingsFrame(text(R.string.hooks), actions.back, modifier, under) {
        val page = shown.page
        if (page == null) {
            Alone {
                when {
                    link != null && !link.trying -> {
                        Unreached(link, actions.again)
                    }

                    shown.failed == HookFailure.OldComputer -> {
                        Notice(text(R.string.computer_must_update, shown.computer), text(R.string.hooks_old))
                    }

                    shown.failed != null -> {
                        Unread(shown.failed, actions.again)
                    }

                    else -> {
                        Reading()
                    }
                }
            }
            return@SettingsFrame
        }
        val entries = remember(page, shown, folds.toMap()) { entriesOf(shown, page) { folds[it.id] ?: !it.off } }
        Seen(list, entries, actions.seen)
        LazyColumn(
            Modifier.weight(1f).fillMaxWidth(),
            list,
            PaddingValues(horizontal = BESIDE_CARDS, vertical = Edge),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            hooks(entries, shown, page, actions, { id, open -> folds[id] = open }, { opened = it }) {
                actions.folders()
                choosing = true
            }
        }
        // What is open changes under the person's eyes as the list does, and goes with the hook.
        page.groups.firstNotNullOfOrNull { group -> group.rows.find { it.name == opened }?.let { group to it } }?.let { (group, row) ->
            Sheet({ opened = null }) { HookDetail(row, group.owner.title(), shown.agents) }
        }
    }
    if (choosing) {
        Sheet({ choosing = false }) {
            FolderList(shown.folders, shown.project, actions.folders, text(R.string.hooks_project_pick)) {
                choosing = false
                actions.project(it)
            }
        }
    }
}

/** Stands in the place of the list. */
@Composable
private fun ColumnScope.Alone(content: @Composable () -> Unit) = Column(
    Modifier.weight(1f).fillMaxWidth().padding(horizontal = BESIDE_CARDS, vertical = Edge),
    horizontalAlignment = Alignment.CenterHorizontally,
) { Column(Modifier.widthIn(max = SettingsColumn).fillMaxWidth()) { content() } }

@Composable
private fun Unread(why: HookFailure, onAgain: () -> Unit) =
    Notice(text(R.string.hooks_unread), (why as? HookFailure.Refused)?.reason, button = text(R.string.try_again), onClick = onAgain)

/** Which groups the person has folded or unfolded, by [Section.id]. The others stand as they are of themselves. */
@Composable
private fun rememberFolds(): SnapshotStateMap<String, Boolean> = rememberSaveable(
    saver =
        mapSaver({ it.toMap() }, { saved ->
            mutableStateMapOf<String, Boolean>().apply { saved.forEach { (id, open) -> put(id, open as Boolean) } }
        }),
) { mutableStateMapOf() }

/** A group with its name. [off]: it is of a plugin that is switched off, and folded for that. */
internal data class Section(val id: String, val owner: HookOwner?, val rows: List<HookRow>, val off: Boolean = false)

/** What stands on the page from top to bottom, one entry of the lazy list each. */
internal sealed interface HookEntry {
    val key: String

    data class Head(val of: Section, val open: Boolean) : HookEntry {
        override val key get() = "head/${of.id}"
    }

    /** Which project it is, and whether its hooks run. */
    data object Project : HookEntry {
        override val key get() = "project"
    }

    /** Two of one file may go by one switch, and so by one name. */
    data class One(val row: HookRow, val section: String, val place: Int, val last: Boolean) : HookEntry {
        override val key get() = "hook/$section/$place"
    }

    /** What stands where a group has no hooks. */
    data class Empty(val section: String, val says: Says) : HookEntry {
        override val key get() = "empty/$section"
    }

    enum class Says { None, NoneAtAll, NoneInProject, Reading, Unread }
}

private const val OWN = "own"
private const val PROJECT = "project"

internal fun entriesOf(shown: HooksShown, page: HookPage, isOpen: (Section) -> Boolean): List<HookEntry> {
    val (projects, others) = page.groups.partition { it.owner is HookOwner.Project }
    val entries = ArrayList<HookEntry>()

    fun section(of: Section, empty: HookEntry.Says, before: HookEntry? = null) {
        val open = isOpen(of)
        entries += HookEntry.Head(of, open)
        if (!open) return
        before?.let { entries += it }
        of.rows.forEachIndexed { place, row -> entries += HookEntry.One(row, of.id, place, place == of.rows.lastIndex) }
        if (of.rows.isEmpty()) entries += HookEntry.Empty(of.id, empty)
    }
    if (others.isEmpty()) {
        entries += HookEntry.Empty(OWN, HookEntry.Says.NoneAtAll)
    } else if (others.none { it.owner == HookOwner.Own || it.owner == HookOwner.Env }) {
        section(Section(OWN, HookOwner.Own, emptyList()), HookEntry.Says.None)
    }
    others.forEach { section(it.section(), HookEntry.Says.None) }
    val rows = if (shown.projectRead) projects.flatMap { it.rows } else emptyList()
    val says =
        when {
            shown.projectRead -> HookEntry.Says.NoneInProject
            shown.failed != null -> HookEntry.Says.Unread
            else -> HookEntry.Says.Reading
        }
    if (shown.project == null) {
        entries += HookEntry.Head(Section(PROJECT, null, emptyList()), open = true)
        entries += HookEntry.Project
    } else {
        section(Section(PROJECT, null, rows), says, HookEntry.Project)
    }
    return entries
}

private fun HookGroup.section(): Section = when (val owner = owner) {
    is HookOwner.Plugin -> Section("plugin/${owner.id}", owner, rows, off = rows.any { it.quiet == HookQuiet.PluginOff })
    else -> Section(OWN, owner, rows)
}

@Composable
internal fun HookOwner?.title(): String = when (this) {
    HookOwner.Own -> text(R.string.hooks_own)
    HookOwner.Env -> text(R.string.hooks_env)
    is HookOwner.Plugin -> title
    is HookOwner.Project -> folderName(path)
    null -> text(R.string.hooks_project)
}

/** Tells which of the hooks are on the screen from top to bottom. */
@Composable
private fun Seen(list: LazyListState, entries: List<HookEntry>, onSeen: (Set<String>) -> Unit) {
    LaunchedEffect(list, entries) {
        val names = entries.filterIsInstance<HookEntry.One>().filter { it.row.isNew }.associate { it.key to it.row.name }
        if (names.isEmpty()) return@LaunchedEffect
        snapshotFlow {
            val layout = list.layoutInfo
            layout.visibleItemsInfo
                .filter { it.offset >= layout.viewportStartOffset && it.offset + it.size <= layout.viewportEndOffset }
                .mapNotNullTo(HashSet()) { names[it.key] }
        }.collect { if (it.isNotEmpty()) onSeen(it) }
    }
}

private val Place = Modifier.widthIn(max = SettingsColumn).fillMaxWidth()

/** Between two groups. The name of a group has as much room over it as a finger needs. */
private val BETWEEN = 14.dp

private fun LazyListScope.hooks(
    entries: List<HookEntry>,
    shown: HooksShown,
    page: HookPage,
    actions: HooksActions,
    onFold: (id: String, open: Boolean) -> Unit,
    onOpen: (name: String) -> Unit,
    onProject: () -> Unit,
) {
    val link = shown.link
    if (link != null && !link.trying) item("link") { Column(Place.padding(bottom = 28.dp)) { Unreached(link, actions.again) } }
    // Without a hook there is nothing to switch off, unless that is what was done.
    val any = page.groups.isNotEmpty() || !page.all.on
    item("all") { All(page, any, shown, actions) }
    itemsIndexed(entries, { _, entry -> entry.key }, { _, entry -> entry::class }) { _, entry ->
        when (entry) {
            is HookEntry.Head -> {
                Head(entry, shown.agents, Place.padding(top = BETWEEN)) { onFold(entry.of.id, !entry.open) }
            }

            HookEntry.Project -> {
                Project(shown, page.folder?.takeIf { shown.projectRead }, actions, onProject, Place.padding(bottom = 10.dp))
            }

            is HookEntry.One -> {
                Column(Place.partOfCard(first = entry.place == 0, last = entry.last)) {
                    if (entry.place > 0) Hairline(Modifier.padding(start = 14.dp))
                    val row = entry.row
                    HookLine(row, shown.there && page.all.on, shown.lost[row.name], { onOpen(row.name) }, { actions.switch(row.name, it) })
                }
            }

            is HookEntry.Empty -> {
                Empty(entry, shown.failed, actions.again, Place.padding(top = if (entry.says == HookEntry.Says.NoneAtAll) 28.dp else 0.dp))
            }
        }
    }
    if (page.problems.isNotEmpty()) item("problems") { Problems(page.problems, Place.padding(top = 28.dp)) }
}

/** The switch over all of them, and what they are. */
@Composable
private fun All(page: HookPage, any: Boolean, shown: HooksShown, actions: HooksActions) {
    Column(Place, Arrangement.spacedBy(8.dp)) {
        if (any) {
            val all = page.all
            val busy = rememberLasting(all.isChanging && shown.there, UNDER_WAY_MS)
            val lost = shown.lost[HookChanges.ALL]
            val resources = LocalResources.current
            val wrong = lost?.let(resources::notMade) ?: all.refused?.let(resources::notMade)
            Lines({
                SwitchLine(
                    text(R.string.hooks_run),
                    text(R.string.hooks_none_runs).takeIf { !all.on },
                    all.on,
                    { if (!all.isChanging) actions.all(it) },
                    enabled = shown.there,
                    busy = busy,
                    below = wrong?.let { { NotMade(all.refused, lost) } },
                )
            })
        }
        Text(text(R.string.hooks_about), Modifier.padding(horizontal = 14.dp), color = Coy.colors.muted, style = Type.meta.breaking)
    }
}

/** The name of a group, which folds it. Folded, it says how many there are. */
@Composable
private fun Head(head: HookEntry.Head, agents: Map<String, String>, modifier: Modifier, onFold: () -> Unit) {
    val colors = Coy.colors
    val (section, open) = head
    // Until one is chosen there is nothing to fold.
    val folds = section.owner != null || section.rows.isNotEmpty()
    val row = @Composable {
        Row(
            Modifier.fillMaxWidth().heightIn(min = TouchSize).padding(vertical = 8.dp),
            Arrangement.spacedBy(8.dp),
            Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                val of = if (section.off) R.string.hooks_plugin_off else R.string.hooks_plugin
                val new = section.rows.count { it.isNew }
                Facts(
                    listOfNotNull(
                        Fact(section.owner.title(), colors.text, givesWay = true),
                        Fact(text(of), colors.muted).takeIf { section.owner is HookOwner.Plugin },
                        if (open) null else Fact(counted(R.plurals.hooks_count, section.rows.size), colors.muted),
                        if (open || new == 0) null else Fact(counted(R.plurals.hooks_new_count, new), colors.muted),
                    ),
                    style = Type.label.breaking,
                    lines = 3,
                )
                // A plugin is given to agents and to models as a whole: what holds for one of its hooks holds for all of them.
                val first = section.rows.firstOrNull()?.takeIf { section.owner is HookOwner.Plugin }
                val whom =
                    listOfNotNull(
                        first?.let { LocalResources.current.onlyFor(it.agents, agents, short = true) },
                        text(R.string.hook_some_models).takeIf { first?.byModel == true },
                    )
                if (whom.isNotEmpty()) Facts(whom.map { Fact(it) }, color = colors.muted, style = Type.meta.breaking)
            }
            if (folds) Glyph(if (open) Icons.Unfold else Icons.Right, size = 18.dp, tint = colors.muted)
        }
    }
    if (!folds) return Column(modifier.semantics(mergeDescendants = true) { heading() }) { row() }
    Pressable(
        onFold,
        modifier.semantics {
            heading()
            val fold = {
                onFold()
                true
            }
            if (open) collapse(action = fold) else expand(action = fold)
        },
    ) { row() }
}

/** Which project it is, which another can be chosen for, and whether its hooks run. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Project(shown: HooksShown, folder: HookFolder?, actions: HooksActions, onProject: () -> Unit, modifier: Modifier) {
    val colors = Coy.colors
    Column(modifier, Arrangement.spacedBy(10.dp)) {
        FlowRow(
            Modifier.fillMaxWidth(),
            Arrangement.SpaceBetween,
            Arrangement.spacedBy(4.dp),
            itemVerticalAlignment = Alignment.CenterVertically,
        ) {
            val name = shown.project?.let(::folderName) ?: text(R.string.hooks_project_pick)
            Row(Modifier.alpha(if (shown.there) 1f else NOT_NOW)) {
                Chip(Icons.Folder, name, text(R.string.hooks_project)) { if (shown.there) onProject() }
            }
            when (folder?.answer) {
                FolderAnswer.None -> {
                    Text(text(R.string.hooks_unanswered), Modifier.padding(horizontal = 4.dp), color = colors.warning, style = Type.label)
                }

                FolderAnswer.Yes, FolderAnswer.No -> {
                    val ask = { if (!folder.isChanging) actions.answer(folder.path, FolderAnswer.None) }
                    Act(text(R.string.hooks_ask_again), ask, look = Look.Bare, enabled = shown.there)
                }

                null -> {}
            }
        }
        if (folder != null) {
            val answers = listOf(FolderAnswer.Yes to R.string.hooks_do_run, FolderAnswer.No to R.string.hooks_do_not_run)
            FewChoices(answers.map { text(it.second) }, answers.indexOfFirst { it.first == folder.answer }, enabled = shown.there) {
                val answer = answers[it].first
                if (!folder.isChanging && answer != folder.answer) actions.answer(folder.path, answer)
            }
            NotMade(folder.refused, shown.lost[folder.path])
        }
    }
}

@Composable
private fun Empty(entry: HookEntry.Empty, failed: HookFailure?, onAgain: () -> Unit, modifier: Modifier) {
    val quiet = @Composable { words: String -> Text(words, color = Coy.colors.muted, style = Type.body.breaking) }
    Column(modifier) {
        when (entry.says) {
            HookEntry.Says.Unread -> {
                Unread(failed ?: HookFailure.Failed, onAgain)
            }

            HookEntry.Says.Reading -> {
                Reading()
            }

            HookEntry.Says.NoneAtAll -> {
                Card {
                    Text(text(R.string.hooks_none), style = Type.entry)
                    quiet(text(R.string.hooks_from))
                }
            }

            HookEntry.Says.None -> {
                Card { quiet(text(R.string.hooks_none)) }
            }

            HookEntry.Says.NoneInProject -> {
                Card { quiet(text(R.string.hooks_project_none)) }
            }
        }
    }
}

/** The files that the computer could not read, or something in them, in its own words. */
@Composable
private fun Problems(problems: List<HookProblem>, modifier: Modifier) {
    Column(modifier, Arrangement.spacedBy(8.dp)) {
        Text(text(R.string.hooks_problems), Modifier.semantics { heading() }, color = Coy.colors.text, style = Type.label)
        val each =
            problems.map { problem ->
                @Composable {
                    Column(
                        Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}.padding(horizontal = 14.dp, vertical = 12.dp),
                        Arrangement.spacedBy(3.dp),
                    ) {
                        Text(withoutDisguise(problem.file), style = Type.code)
                        Text(problem.text, color = Coy.colors.muted, style = Type.meta.breaking)
                    }
                }
            }
        Lines(*each.toTypedArray())
    }
}

/** A card whose lines are entries of a lazy list: each draws its part of it. */
@Composable
private fun Modifier.partOfCard(first: Boolean, last: Boolean): Modifier {
    val (plate, line) = Coy.colors.base to Coy.colors.borderMuted
    val (above, below) = (if (first) CARD_CORNER else 0.dp) to (if (last) CARD_CORNER else 0.dp)
    return clip(RoundedCornerShape(above, above, below, below))
        .drawBehind {
            val round = CornerRadius(CARD_CORNER.toPx())
            val width = 1.dp.toPx()
            // What is above and below lies outside, and is cut off.
            val top = if (first) 0f else -2 * round.y
            val bottom = size.height + if (last) 0f else 2 * round.y
            drawRoundRect(plate, Offset(0f, top), Size(size.width, bottom - top), round)
            drawRoundRect(line, Offset(width / 2, top + width / 2), Size(size.width - width, bottom - top - width), round, Stroke(width))
        }
}
