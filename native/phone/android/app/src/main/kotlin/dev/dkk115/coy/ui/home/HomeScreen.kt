package dev.dkk115.coy.ui.home

import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.core.BookTrouble
import dev.dkk115.coy.markdown.plainWords
import dev.dkk115.coy.model.Ask
import dev.dkk115.coy.model.Asks
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.Decision
import dev.dkk115.coy.model.End
import dev.dkk115.coy.model.FileQuestion
import dev.dkk115.coy.model.Home
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.RequestRef
import dev.dkk115.coy.model.Session
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.Traffic
import dev.dkk115.coy.model.Trouble
import dev.dkk115.coy.model.folderName
import dev.dkk115.coy.store.Archived
import dev.dkk115.coy.store.Outgoing
import dev.dkk115.coy.store.Reply
import dev.dkk115.coy.ui.conversation.figure
import dev.dkk115.coy.ui.files.FileQuestionCard
import dev.dkk115.coy.ui.files.TrafficRow
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Asked
import dev.dkk115.coy.ui.parts.BesideLine
import dev.dkk115.coy.ui.parts.Card
import dev.dkk115.coy.ui.parts.Deciding
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Fact
import dev.dkk115.coy.ui.parts.Facts
import dev.dkk115.coy.ui.parts.FactsAndText
import dev.dkk115.coy.ui.parts.Further
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.GroupName
import dev.dkk115.coy.ui.parts.Hairline
import dev.dkk115.coy.ui.parts.IconAct
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.LinkAdvice
import dev.dkk115.coy.ui.parts.LinkLine
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.Notice
import dev.dkk115.coy.ui.parts.Offers
import dev.dkk115.coy.ui.parts.Pressable
import dev.dkk115.coy.ui.parts.Renaming
import dev.dkk115.coy.ui.parts.StepRing
import dev.dkk115.coy.ui.parts.Target
import dev.dkk115.coy.ui.parts.TroubleCard
import dev.dkk115.coy.ui.parts.WorkingMark
import dev.dkk115.coy.ui.parts.about
import dev.dkk115.coy.ui.parts.calmTaps
import dev.dkk115.coy.ui.parts.facts
import dev.dkk115.coy.ui.parts.icon
import dev.dkk115.coy.ui.parts.largeText
import dev.dkk115.coy.ui.parts.linkWords
import dev.dkk115.coy.ui.parts.name
import dev.dkk115.coy.ui.parts.rememberNow
import dev.dkk115.coy.ui.parts.roomOverKeyboard
import dev.dkk115.coy.ui.parts.why
import dev.dkk115.coy.ui.parts.withText
import dev.dkk115.coy.ui.task.NewTask
import dev.dkk115.coy.ui.task.TaskField
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.LocalMotion
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.CoreText
import dev.dkk115.coy.words.ago
import dev.dkk115.coy.words.counted
import dev.dkk115.coy.words.goesOn
import dev.dkk115.coy.words.moment
import dev.dkk115.coy.words.text

/** The list stays a column on a screen that is wider than it can be read. */
private val LIST = 680.dp

/** What a person can do on the first screen. */
@Immutable
data class HomeActions(
    val open: (SessionRef) -> Unit = {},
    val request: (RequestRef) -> Unit = {},
    val decide: (RequestRef, Decision) -> Unit = { _, _ -> },
    val openStarting: (String) -> Unit = {},
    val older: () -> Unit = {},
    val connectAgain: (String) -> Unit = {},
    val settings: () -> Unit = {},
    /** The page on which tasks are looked for. */
    val find: () -> Unit = {},
    /** Connects the phone with a computer, a new one or one that does not know it any more. */
    val connect: () -> Unit = {},
    /** Has the phone ask whether the app may use the local network, or opens its settings. */
    val allowNetwork: () -> Unit = {},
    val troubleRead: () -> Unit = {},
    val answerFiles: (FileQuestion, Reply) -> Unit = { _, _ -> },
    /** The files that pass between the phone and a computer. */
    val files: (String) -> Unit = {},
    val archive: (Session) -> Unit = {},
    val rename: (SessionRef, String) -> Unit = { _, _ -> },
    /** Brings the conversation back that was archived last. */
    val takeBack: () -> Unit = {},
    val archivedSeen: () -> Unit = {},
    val renewedSeen: () -> Unit = {},
    /** Leads to where the app is updated. Null in one that does not renew itself. */
    val update: (() -> Unit)? = null,
)

/**
 * The first screen answers three questions without a tap: does anything wait for me, how far is it, and what shall it do next? The groups
 * stand in that order and are there only when they have something. [task]: the field for a new one, which stays where it is while the person
 * writes; null while there is no computer to work. [chosen]: the session that is open beside this list on a tablet.
 * [trouble]: what was wrong with the file of the computers. [networkRefused]: the phone does not ask for the local network any more.
 * [files]: what is on its way, one line for each computer, and [questions]: what the person is asked about files.
 * [archived]: the conversation that has left the list just now. [newer]: a newer version of the app waits in the settings, and [renewed]: the
 * version that the app has just been updated to.
 */
@Composable
fun HomeScreen(
    home: Home,
    task: TaskField?,
    actions: HomeActions,
    modifier: Modifier = Modifier,
    chosen: SessionRef? = null,
    trouble: BookTrouble? = null,
    networkRefused: Boolean = false,
    questions: List<FileQuestion> = emptyList(),
    files: List<Traffic> = emptyList(),
    archived: Archived? = null,
    newer: Boolean = false,
    renewed: String? = null,
    list: LazyListState = rememberLazyListState(),
) {
    val colors = Coy.colors
    val focus = LocalFocusManager.current
    val keys = task?.keys
    Column(
        modifier.fillMaxSize().background(colors.sheet).windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal)),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        // Large text leaves the list no line under the name of the computer and what is wrong with it.
        if (roomOverKeyboard(if (largeText) 460.dp else 300.dp)) {
            Head(home, actions, newer)
        } else {
            Spacer(Modifier.windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top)))
        }
        Box(Modifier.weight(1f).fillMaxWidth().touched { keys?.leave(focus) }, Alignment.TopCenter) {
            when {
                !home.empty || trouble != null || questions.isNotEmpty() || files.isNotEmpty() || home.computers.any { it.isOver() || it.isHindered() } -> {
                    Entries(home, actions, chosen, trouble, networkRefused, questions, files, list)
                }

                home.loading -> {
                    Waiting(home)
                }

                else -> {
                    Nothing(home)
                }
            }
        }
        if (archived != null) {
            Hairline()
            ArchivedLine(archived, actions.takeBack, actions.archivedSeen, Modifier.widthIn(max = LIST))
        } else if (renewed != null) {
            Hairline()
            RenewedLine(renewed, actions.renewedSeen, Modifier.widthIn(max = LIST))
        }
        if (task != null) {
            Hairline()
            NewTask(
                task,
                Modifier
                    .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom))
                    .widthIn(max = LIST)
                    .padding(horizontal = 12.dp, vertical = if (roomOverKeyboard()) 10.dp else 4.dp),
                asked = home.waiting.isNotEmpty(),
            )
        }
    }
}

/** Tells of each touch on this, once the finger is up or draws it along. What lies under the finger has the touch all the same. */
private fun Modifier.touched(on: () -> Unit): Modifier = pointerInput(on) {
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false, PointerEventPass.Final)
        do {
            val event = awaitPointerEvent(PointerEventPass.Final)
            val drawn = event.changes.any { (it.position - down.position).getDistance() > viewConfiguration.touchSlop }
        } while (!drawn && event.changes.any { it.pressed })
        on()
    }
}

private fun Computer.isOver() = link is Link.Ended

/** Only the person's leave to use the local network is missing. */
private fun Computer.isHindered() = when (val link = link) {
    is Link.Connecting -> link.trouble == Trouble.LocalNetwork
    is Link.Reconnecting -> link.trouble == Trouble.LocalNetwork
    is Link.Online, is Link.Ended -> false
}

@Composable
private fun Head(home: Home, actions: HomeActions, newer: Boolean) {
    val one = home.computers.singleOrNull()
    Row(
        Modifier
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top))
            .widthIn(max = LIST)
            .fillMaxWidth()
            .heightIn(min = 60.dp)
            .padding(start = Edge, end = 6.dp, top = 8.dp, bottom = 4.dp),
        // The name stays where it is when a line comes under it.
        verticalAlignment = Alignment.Top,
    ) {
        Column(Modifier.weight(1f).padding(top = 9.dp)) {
            Text(
                one?.name ?: counted(R.plurals.computers, home.computers.size),
                Modifier.semantics { heading() },
                style = Type.page,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            // One that is over has a card of its own, with what to do.
            home.computers.filter { !it.there && !it.isOver() }.forEach { LinkLine(it) }
        }
        if (home.computers.any { it.there }) IconAct(Icons.Search, text(R.string.find_tasks), actions.find, tint = Coy.colors.muted)
        val settings = listOfNotNull(R.string.settings, R.string.update_there.takeIf { newer }).map { text(it) }
        Box {
            IconAct(Icons.Sliders, settings.joinToString(), actions.settings, tint = Coy.colors.muted)
            if (newer) Box(Modifier.align(Alignment.TopEnd).padding(10.dp).size(8.dp).background(Coy.colors.accent, CircleShape))
        }
    }
}

@Composable
private fun Entries(
    home: Home,
    actions: HomeActions,
    chosen: SessionRef?,
    trouble: BookTrouble?,
    networkRefused: Boolean,
    questions: List<FileQuestion>,
    files: List<Traffic>,
    list: LazyListState,
) {
    val resources = LocalResources.current
    val core = remember(resources) { CoreText(resources) }
    var renames by remember { mutableStateOf<Session?>(null) }
    renames?.let { one -> Renaming(one.title, { actions.rename(one.ref, it) }, { renames = null }) }
    LazyColumn(Modifier.fillMaxSize(), list, PaddingValues(bottom = 16.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        val noted = Modifier.widthIn(max = LIST).padding(horizontal = 12.dp).padding(top = 8.dp)
        if (trouble != null) item("trouble") { TroubleCard(trouble, actions.troubleRead, moving().then(noted)) }
        if (home.computers.any { it.isHindered() }) {
            item("network") {
                Notice(
                    text(R.string.local_network),
                    text(if (networkRefused) R.string.local_network_settings else R.string.local_network_why),
                    moving().then(noted),
                    text(if (networkRefused) R.string.phone_settings else R.string.go_on),
                    actions.allowNetwork,
                )
            }
        }
        // Under the name with its state, and away when the person scrolls: large text has no room for it all the time.
        val away = home.computers.singleOrNull()?.takeIf { !it.there && !it.isOver() && !it.isHindered() }
        if (away != null) {
            item("advice") { LinkAdvice(away, moving().widthIn(max = LIST).fillMaxWidth().padding(start = Edge + 15.dp.withText() + 6.dp, end = Edge)) }
        }
        // The one key was that of all of them, so this is one piece of news.
        val (strange, over) = home.computers.filter { it.isOver() }.partition { it.link == Link.Ended(End.KeyGone) }
        if (strange.isNotEmpty()) {
            item("key") {
                // One may have been connected again since, and then it is not all of them.
                val all = strange.size == home.computers.size
                Notice(
                    text(if (all) R.string.key_gone else R.string.must_connect_anew),
                    listOfNotNull(strange.joinToString { it.name }.takeIf { !all }, text(R.string.key_gone_why)).joinToString("\n"),
                    moving().then(noted),
                    text(R.string.connect_computer),
                    actions.connect,
                )
            }
        }
        items(over, key = { "over/${it.id}" }) { Over(it, { actions.connectAgain(it.id) }, actions.connect, actions.update, moving().then(noted)) }
        items(questions, key = { "files/ask/${it.computer}/${it.comes}" }) { question ->
            val computer = home.computer(question.computer)
            val from =
                question.files.singleOrNull()?.agent?.let { ref ->
                    computer?.sessions?.find { it.ref == ref }?.title?.ifEmpty { null }?.lineSequence()?.first()
                }
            FileQuestionCard(question, from, computer?.name, { actions.answerFiles(question, it) }, moving().then(noted).calmTaps(list))
        }
        items(files, key = { "files/${it.computer}" }) { traffic ->
            val computer = home.computer(traffic.computer)
            TrafficRow(
                traffic,
                computer?.name?.takeIf {
                    home.several
                },
                computer?.there == true,
                { actions.files(traffic.computer) },
                moving().widthIn(max = LIST).padding(top = 4.dp),
            )
        }
        if (home.waiting.isNotEmpty()) {
            item("waiting") { GroupName(text(R.string.waiting_for_you), moving().widthIn(max = LIST), home.waiting.size) }
            // The first request of a session has the session's own key: once it is answered, the card goes to where the session is then.
            val firsts = home.waiting.distinctBy { it.request.session }.mapTo(HashSet()) { it.request.ref }
            items(home.waiting, key = { if (it.request.ref in firsts) it.request.session.key() else "ask/${it.request.ref}" }) { ask ->
                AskCard(ask, home, actions, moving().calmTaps(list))
            }
        }
        if (home.working.isNotEmpty() || home.starting.isNotEmpty()) {
            item("working") { GroupName(text(R.string.working), moving().widthIn(max = LIST), home.working.size + home.starting.size) }
            items(home.starting, key = { "starting/${it.id}" }) { Starting(it, home.computer(it.computer), { actions.openStarting(it.id) }, moving()) }
            items(home.working, key = { it.ref.key() }) { session ->
                val there = home.computer(session.ref.computer)?.there == true
                val rename = Further(text(R.string.rename_task), Icons.Pen) { renames = session }
                WorkingEntry(session, home, core, session.ref == chosen, { actions.open(session.ref) }, listOf(rename).takeIf { there }.orEmpty(), moving())
            }
        }
        if (home.recent.isNotEmpty()) {
            item("recent") { GroupName(text(R.string.recent), moving().widthIn(max = LIST)) }
            items(home.recent, key = { it.ref.key() }) { session ->
                val there = home.computer(session.ref.computer)?.there == true
                val further =
                    listOfNotNull(
                        Further(text(R.string.rename_task), Icons.Pen) { renames = session },
                        // One that is about to go on by itself is not done with.
                        Further(text(R.string.archive), Icons.Archive) { actions.archive(session) }.takeIf { session.goesOnAt == null },
                    ).takeIf { there }.orEmpty()
                RecentEntry(session, home, session.ref == chosen, { actions.open(session.ref) }, further, moving())
            }
        }
        if (home.more) {
            item("older") {
                Act(text(R.string.older_tasks), actions.older, moving().padding(top = 8.dp), Look.Bare)
            }
        }
    }
}

private fun SessionRef.key() = "session/$computer/$session"

/** Shows where an entry goes to when the list changes. */
@Composable
private fun LazyItemScope.moving(): Modifier = if (LocalMotion.current) {
    Modifier.animateItem(fadeInSpec = tween(180), placementSpec = spring(dampingRatio = 0.9f, stiffness = 420f), fadeOutSpec = tween(120))
} else {
    Modifier
}

@Composable
private fun AskCard(ask: Ask, home: Home, actions: HomeActions, modifier: Modifier) {
    val colors = Coy.colors
    val resources = LocalResources.current
    val request = ask.request
    val asks = request.asks
    val computer = home.computer(request.session.computer)
    val now = rememberNow(everyMs = 30_000)
    val whole = { actions.request(request.ref) }
    val target = (asks as? Asks.Leave)?.target ?: (asks as? Asks.Command)?.question
    var legible by remember(target) { mutableStateOf(if (target == null) true else null) }
    Card(modifier.widthIn(max = LIST).padding(horizontal = 12.dp).padding(bottom = 8.dp), padding = 0.dp) {
        Pressable(whole, Modifier.fillMaxWidth(), says = text(R.string.details)) {
            Column(Modifier.padding(start = 14.dp, end = 14.dp, top = 12.dp, bottom = 10.dp), Arrangement.spacedBy(9.dp)) {
                Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                    Glyph(asks.icon, size = 18.dp, tint = colors.warning)
                    Facts(asks.facts(), Modifier.weight(1f), style = Type.label, lines = if (largeText) 2 else 1)
                    Text(remember(now, resources) { resources.ago(request.askedAt, now) }, color = colors.muted, style = Type.meta)
                }
                when (asks) {
                    is Asks.Leave -> asks.target?.let { Target(it, lines = 2, change = asks.change) { whole -> legible = whole } }
                    is Asks.Questions -> Text(asks.questions[0].text, style = Type.entry, maxLines = 4, overflow = TextOverflow.Ellipsis)
                    is Asks.Command -> Asked(asks, lines = 4) { whole -> legible = whole }
                    is Asks.AtTheComputer -> Text(asks.about(), style = Type.entry, maxLines = 2, overflow = TextOverflow.Ellipsis)
                }
                val from = facts(ask.session?.title, computer?.name?.takeIf { home.several }).map { it.copy(givesWay = true) }
                val reason = resources.why(request).takeIf { asks is Asks.Leave }
                if (reason != null) Text(reason, color = colors.muted, style = Type.body, maxLines = 2, overflow = TextOverflow.Ellipsis)
                Facts(from, color = colors.muted, style = Type.meta, lines = 1)
            }
        }
        Deciding(
            request,
            ask.fate,
            computer,
            legible,
            { actions.decide(request.ref, it) },
            whole,
            Modifier.fillMaxWidth().padding(start = 10.dp, end = 10.dp, bottom = 10.dp),
        )
    }
}

/** [under]: what there is to say of it, and [said] behind that, which goes on in the next of the [lines]. [further]: what a long press offers. */
@Composable
internal fun Entry(
    title: String,
    under: List<Fact>,
    onClick: () -> Unit,
    modifier: Modifier,
    chosen: Boolean = false,
    time: String? = null,
    said: String = "",
    lines: Int = 1,
    further: List<Further> = emptyList(),
    mark: (@Composable () -> Unit)? = null,
) {
    // A long press opens the menu, so that nothing is archived by a finger that has rested too long.
    var offers by remember { mutableStateOf(false) }
    val colors = Coy.colors
    Pressable(
        onClick,
        modifier.widthIn(max = LIST).fillMaxWidth().padding(horizontal = 8.dp),
        shape = RoundedCornerShape(12.dp),
        plate = if (chosen) colors.plate else androidx.compose.ui.graphics.Color.Transparent,
        further = Further(text(R.string.show_more)) { offers = true }.takeIf { further.isNotEmpty() },
    ) {
        Offers(further, offers) { offers = false }
        Row(Modifier.fillMaxWidth().heightIn(min = 60.dp).padding(horizontal = 12.dp, vertical = 9.dp)) {
            if (mark != null) BesideLine(Type.entry, Modifier.padding(end = 8.dp)) { mark() }
            Column(Modifier.weight(1f), Arrangement.spacedBy(1.dp)) {
                Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp)) {
                    Text(title, Modifier.weight(1f), style = Type.entry, maxLines = if (largeText) 2 else 1, overflow = TextOverflow.Ellipsis)
                    if (time != null && !largeText) Text(time, Modifier.padding(top = 2.dp), color = colors.muted, style = Type.meta)
                }
                FactsAndText(facts(time.takeIf { largeText }) + under, said, color = colors.muted, style = Type.body, lines = lines)
            }
        }
    }
}

@Composable
private fun Session.name(): String = title.ifEmpty { text(R.string.new_task) }.lineSequence().first()

private fun Session.place(home: Home): List<Fact> =
    facts(home.computer(ref.computer)?.name?.takeIf { home.several }, folder?.let(::folderName)).map { it.copy(givesWay = true) }

@Composable
private fun WorkingEntry(session: Session, home: Home, core: CoreText, chosen: Boolean, onClick: () -> Unit, further: List<Further>, modifier: Modifier) {
    val resources = LocalResources.current
    val computer = home.computer(session.ref.computer)
    val there = computer?.there == true
    val now = rememberNow(everyMs = if (there && session.doing != null) 1_000 else 30_000)
    // Nobody knows what goes on at a computer that is away: what was last seen is told with its time.
    val state =
        when {
            !there -> listOfNotNull(computer?.lastThere?.let { text(R.string.working_as_of, resources.ago(it, now)) })

            session.doing != null -> core.doing(session.doing, session.waitsFor, now)

            session.waitsFor != null -> listOf(core.work(null, session.waitsFor))

            // That it works is what the group is called.
            else -> emptyList()
        }
    val begins = session.begins.takeIf { state.isEmpty() }.orEmpty()
    val far = session.far
    val facts = listOfNotNull(far?.figure(Coy.colors.text)) + state.map { Fact(it) } + session.place(home)
    Entry(session.name(), facts, onClick, modifier, chosen, said = begins, further = further) {
        when {
            !there -> Glyph(Icons.Clock, size = 17.dp, tint = Coy.colors.muted)
            far != null -> StepRing(far.part, size = 16.dp, moves = session.waitsFor == null)
            else -> WorkingMark(size = 16.dp)
        }
    }
}

@Composable
private fun RecentEntry(session: Session, home: Home, chosen: Boolean, onClick: () -> Unit, further: List<Further>, modifier: Modifier) {
    val resources = LocalResources.current
    val now = rememberNow(everyMs = 30_000)
    val said = session.said?.let(::plainWords) ?: session.begins
    // One that a computer which is away was to go on with by now may have gone on.
    val goesOnAt = session.goesOnAt?.takeIf { home.computer(session.ref.computer)?.there == true || it > now }
    val waits = goesOnAt?.let { Fact(resources.goesOn(it, now), Coy.colors.text) }
    Entry(
        session.name(),
        listOfNotNull(waits) + session.place(home),
        onClick,
        modifier,
        chosen,
        // Beside a large text both times would stand next to each other, and the one to come is what counts.
        time =
            remember(session.activeAt, now, resources) {
                resources.moment(session.activeAt, now)
            }.takeIf { goesOnAt == null || !largeText },
        said = said.replace('\n', ' '),
        lines = 2,
        mark = goesOnAt?.let { { Glyph(Icons.Clock, size = 17.dp, tint = Coy.colors.muted) } },
        further = further,
    )
}

@Composable
private fun Starting(task: Outgoing, computer: Computer?, onClick: () -> Unit, modifier: Modifier) {
    val colors = Coy.colors
    val state =
        when (task.state) {
            Outgoing.State.Waiting -> R.string.starts_later
            Outgoing.State.Going, Outgoing.State.Arrived -> R.string.starting
            Outgoing.State.Refused -> R.string.start_refused
            Outgoing.State.Unsure -> R.string.start_unsure
        }
    val under = facts(text(state), task.folder?.let(::folderName), computer?.name.takeIf { task.stuck })
    Entry(task.title(), under, onClick, modifier, lines = 2) {
        when (task.state) {
            Outgoing.State.Waiting -> Glyph(Icons.Clock, size = 17.dp, tint = colors.muted)
            Outgoing.State.Going, Outgoing.State.Arrived -> WorkingMark(size = 16.dp)
            Outgoing.State.Refused, Outgoing.State.Unsure -> Glyph(Icons.Alert, size = 18.dp, tint = colors.warning)
        }
    }
}

/** What was asked, until the session has a title. One that was started with a picture alone has no words. */
@Composable
internal fun Outgoing.title(): String = text.lineSequence().first().ifEmpty { text(R.string.new_task) }

/** A computer that is not tried any more, with what the person can do. */
@Composable
private fun Over(computer: Computer, onAgain: () -> Unit, onConnect: () -> Unit, onUpdate: (() -> Unit)?, modifier: Modifier) {
    val resources = LocalResources.current
    val now = rememberNow(everyMs = 30_000)
    val words = remember(computer, now, resources) { resources.linkWords(computer, now) } ?: return
    val (button, onClick) =
        when {
            computer.link == Link.Ended(End.Removed) -> R.string.connect_computer to onConnect
            computer.link == Link.Ended(End.AppTooOld) && onUpdate != null -> R.string.update_now to onUpdate
            words.again -> R.string.connect_again to onAgain
            else -> null to {}
        }
    Notice(words.what, words.how, modifier, button?.let { text(it) }, onClick, last = words.last)
}

@Composable
private fun Waiting(home: Home) {
    val trying = home.computers.any { it.there }
    // The head says that it connects. A second mark for the same wait would be one too many.
    if (trying) {
        Row(Modifier.padding(top = 48.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            WorkingMark(color = Coy.colors.muted)
            Text(text(R.string.loading), color = Coy.colors.muted, style = Type.body)
        }
    }
}

@Composable
private fun Nothing(home: Home) {
    Column(Modifier.fillMaxSize().padding(horizontal = 32.dp), Arrangement.spacedBy(6.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
        Text(text(R.string.home_empty), style = Type.title, textAlign = TextAlign.Center)
        home.computers.firstOrNull()?.let {
            Text(text(R.string.home_empty_how, it.name), color = Coy.colors.muted, style = Type.body, textAlign = TextAlign.Center)
        }
    }
}
