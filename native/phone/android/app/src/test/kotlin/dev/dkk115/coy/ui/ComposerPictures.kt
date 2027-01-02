package dev.dkk115.coy.ui

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Shader
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import dev.dkk115.coy.R
import dev.dkk115.coy.core.Folder
import dev.dkk115.coy.model.Back
import dev.dkk115.coy.model.Became
import dev.dkk115.coy.model.Change
import dev.dkk115.coy.model.ChangedFile
import dev.dkk115.coy.model.ChangedLine
import dev.dkk115.coy.model.ChangedPart
import dev.dkk115.coy.model.Goal
import dev.dkk115.coy.model.GoalState
import dev.dkk115.coy.model.GoingBack
import dev.dkk115.coy.model.Home
import dev.dkk115.coy.model.LineKind
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.ModelChoice
import dev.dkk115.coy.model.ModelsRead
import dev.dkk115.coy.model.Named
import dev.dkk115.coy.model.PendingUndo
import dev.dkk115.coy.model.PieceState
import dev.dkk115.coy.model.Say
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.SkillName
import dev.dkk115.coy.model.StartContext
import dev.dkk115.coy.model.StartItem
import dev.dkk115.coy.model.StartPart
import dev.dkk115.coy.model.Told
import dev.dkk115.coy.model.UndoTold
import dev.dkk115.coy.model.WayBack
import dev.dkk115.coy.store.Archived
import dev.dkk115.coy.store.Findings
import dev.dkk115.coy.store.Inside
import dev.dkk115.coy.store.Outgoing
import dev.dkk115.coy.store.Piece
import dev.dkk115.coy.ui.changes.ChangesActions
import dev.dkk115.coy.ui.changes.ChangesScreen
import dev.dkk115.coy.ui.changes.ChangesShown
import dev.dkk115.coy.ui.changes.Lines
import dev.dkk115.coy.ui.changes.Undoing
import dev.dkk115.coy.ui.conversation.AddDetail
import dev.dkk115.coy.ui.conversation.Adding
import dev.dkk115.coy.ui.conversation.BranchAct
import dev.dkk115.coy.ui.conversation.Bubble
import dev.dkk115.coy.ui.conversation.ConversationScreen
import dev.dkk115.coy.ui.conversation.FieldFiles
import dev.dkk115.coy.ui.conversation.GoalActions
import dev.dkk115.coy.ui.conversation.GoalAround
import dev.dkk115.coy.ui.conversation.GoalDetail
import dev.dkk115.coy.ui.conversation.Keys
import dev.dkk115.coy.ui.conversation.MessageActs
import dev.dkk115.coy.ui.conversation.Names
import dev.dkk115.coy.ui.conversation.ReturnActions
import dev.dkk115.coy.ui.conversation.ReturnAsked
import dev.dkk115.coy.ui.conversation.ReturnDetail
import dev.dkk115.coy.ui.conversation.ShownPiece
import dev.dkk115.coy.ui.conversation.Talk
import dev.dkk115.coy.ui.conversation.TalkActions
import dev.dkk115.coy.ui.conversation.UsageAsked
import dev.dkk115.coy.ui.find.FindActions
import dev.dkk115.coy.ui.find.FindScreen
import dev.dkk115.coy.ui.home.HomeActions
import dev.dkk115.coy.ui.home.HomeScreen
import dev.dkk115.coy.ui.parts.Confirming
import dev.dkk115.coy.ui.parts.LocalShots
import dev.dkk115.coy.ui.parts.ModelField
import dev.dkk115.coy.ui.parts.ModelPages
import dev.dkk115.coy.ui.parts.Renaming
import dev.dkk115.coy.ui.parts.ShotAt
import dev.dkk115.coy.ui.parts.Shots
import dev.dkk115.coy.ui.task.ComputerList
import dev.dkk115.coy.ui.task.FolderList
import dev.dkk115.coy.ui.task.Folders
import dev.dkk115.coy.ui.task.StartDetail
import dev.dkk115.coy.ui.task.TaskField
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.words.text
import kotlinx.coroutines.Dispatchers
import java.io.File
import androidx.compose.ui.graphics.Color as Ink

/** A keyboard is a plate of the usual height: the phone tells the app no more of it either. On a phone that lies on its side it is lower. */
@Composable
internal fun OverKeyboard(content: @Composable () -> Unit) {
    val view = LocalView.current
    val density = LocalDensity.current
    val high: Dp = if (view.resources.configuration.screenHeightDp < 480) 196.dp else 262.dp
    LaunchedEffect(Unit) {
        // With its first frames the window tells that there is no keyboard.
        repeat(3) { withFrameNanos {} }
        val keys = Insets.of(0, 0, 0, with(density) { high.roundToPx() })
        val told = WindowInsetsCompat.Builder().setInsets(WindowInsetsCompat.Type.ime(), keys).setVisible(WindowInsetsCompat.Type.ime(), true).build()
        ViewCompat.dispatchApplyWindowInsets(view.rootView, told)
    }
    Box {
        content()
        Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(high).background(Ink(if (Coy.colors.dark) 0xFF303134 else 0xFFD5D8DD)))
    }
}

/** The field for a new task as it is while nobody has touched it; null where there is no computer for one. */
@Composable
internal fun taskOf(
    home: Home,
    typed: String = "",
    folder: String? = null,
    pieces: List<ShownPiece> = emptyList(),
    keys: Boolean = false,
    adding: Adding = Adding(),
): TaskField? {
    val open = home.computers.filter { it.link !is Link.Ended }
    val computer = open.firstOrNull() ?: return null
    val words = remember { TextFieldState(typed) }
    val held = remember { Keys().apply { if (keys) want() } }
    val files = FieldFiles(pieces, computer.there, text(R.string.file_into_task_folder), {}, null, adding)
    return TaskField(
        words,
        computer,
        folder,
        open,
        Folders.Known(listOf(Folder(FOLDER, "coy"), Folder(LONG, "payments"))),
        files,
        keys = held,
        start = begins,
        model = modelNow,
        names = NAMES,
    )
}

/** What a computer answers with where much has a name. */
private val NAMES =
    Names(
        {
            listOf(
                SkillName("release-notes", "Schreibt die Notizen zu einer Version aus den Commits seit dem letzten Tag.", null),
                SkillName("pdf", "Read, create, and edit PDF documents.", null),
                SkillName("xlsx", "Create and analyze spreadsheets and CSV data.", null),
                SkillName("good-korean-claude:chegyejeog-chulonja-v4-style", "", "good-korean-claude"),
                SkillName("browser-use", "Open and operate web pages in a tab beside the conversation.", null),
                SkillName("code-tidy", "Format, lint, and tidy code, and clear out useless tests.", null),
            )
        },
        { words ->
            when (words) {
                "" -> listOf("docs/", "native/", "scripts/", "AGENTS.md", "Cargo.toml", "README.md")
                "bericht" -> listOf("docs/bericht.md", "docs/reports/2026/Quartalsbericht.xlsx", "scripts/bericht/")
                else -> listOf("docs/설계.md", "docs/adr/0040 겍코 엔진 설계 문서.md", "native/설계/")
            }
        },
    )

private val manyShown by lazy { ConfigShown(korean = false) }

/** The model that the computer begins a task on, among those that it has. */
internal val modelNow by lazy { ModelField(ModelsRead.Known(manyShown.models), usual = ModelChoice("anthropic-oauth", "c", "high"), ultracode = false) }

/** What a task would begin with where a person has written much, has a plugin with a server, and another server is slow. */
internal val begins =
    StartContext(
        "38.4k",
        "200k",
        19,
        parts =
            listOf(
                StartPart(StartPart.Kind.Base, "4.9k", page = "instructions"),
                StartPart(StartPart.Kind.Model, "3.2k", page = "instructions"),
                StartPart(StartPart.Kind.Files, "9.1k", listOf(StartItem("$FOLDER/AGENTS.md", "6.3k"), StartItem("/home/mina/.coy/AGENTS.md", "2.8k"))),
                StartPart(StartPart.Kind.Agents, "640", page = "agents"),
                StartPart(StartPart.Kind.Skills, "2.1k", page = "skills"),
                StartPart(StartPart.Kind.Memory, "480"),
                StartPart(StartPart.Kind.Tools, "5.9k"),
                StartPart(StartPart.Kind.Mcp, "12.1k", listOf(StartItem("github", "8.6k"), StartItem("figma", "3.5k")), "mcp"),
            ),
        waiting = listOf("linear"),
    )

private const val FOLDER = "/home/mina/work/coy"
private const val LONG = "/home/mina/work/customer-payments-reconciliation-service"

/** Something that a camera could have taken, and that looks different for each [number]. */
internal fun photo(number: Int, wide: Int = 480, high: Int = 360): File {
    val map = Bitmap.createBitmap(wide, high, Bitmap.Config.ARGB_8888)
    val canvas = Canvas(map)
    val hue = (number * 67 + 200) % 360f
    val ink = Paint(Paint.ANTI_ALIAS_FLAG)

    fun tone(turn: Float, full: Float, bright: Float) = Color.HSVToColor(floatArrayOf((hue + turn) % 360, full, bright))
    ink.shader = LinearGradient(0f, 0f, 0f, high.toFloat(), tone(0f, 0.45f, 0.95f), tone(40f, 0.25f, 1f), Shader.TileMode.CLAMP)
    canvas.drawPaint(ink)
    ink.shader = null
    ink.color = tone(180f, 0.2f, 1f)
    canvas.drawCircle(wide * (0.3f + number % 3 * 0.2f), high * 0.32f, high * 0.11f, ink)
    for ((at, bright) in listOf(0.55f to 0.55f, 0.72f to 0.38f)) {
        ink.color = tone(20f, 0.5f, bright)
        val hills = Path().apply { moveTo(0f, high * (at + 0.1f)) }
        hills.cubicTo(wide * 0.25f, high * (at - 0.2f), wide * 0.45f, high * (at + 0.15f), wide.toFloat(), high * (at - 0.05f))
        hills.lineTo(wide.toFloat(), high.toFloat())
        hills.lineTo(0f, high.toFloat())
        canvas.drawPath(hills.apply { close() }, ink)
    }
    return File.createTempFile("photo-$number-", ".png").apply {
        deleteOnExit()
        outputStream().use { map.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
}

internal fun photos(vararg states: Inside.State): List<Piece> = states.mapIndexed { at, state ->
    val path = if (state == Inside.State.Ready) photo(at).path else "/nowhere"
    Piece("photo$at", "photo-20261223-14320$at.jpg", inside = Inside(path, "image/png", state))
}

private val READY = Inside.State.Ready

private fun List<Piece>.there() = map { ShownPiece(it, PieceState.There) }

private val FILES = listOf(Piece("f1", "Quartalsbericht 2026.xlsx", landed = true), Piece("f2", "changelog.csv", landed = true))

/** The field in every state that it can be in, on the first page and in a conversation. */
internal val COMPOSER: Map<String, Screen> =
    linkedMapOf(
        "task-keys" to task(),
        "task-one" to task({ line }),
        "task-three" to task({ task }),
        "task-thirty" to task({ List(30) { "${it + 1}. $line" }.joinToString("\n") }),
        "task-kept" to task({ line }, keys = false),
        "task-long-folder" to task({ task }, LONG, state = { several() }),
        "task-photo" to task(pieces = { photos(READY) }),
        "task-photos" to task({ line }, FOLDER, { photos(READY, READY, Inside.State.Preparing, Inside.State.Unreadable) }),
        "task-photos-many" to task({ line }, null, { photos(*Array(8) { READY }, Inside.State.TooLarge) }),
        "task-photos-files" to task({ line }, FOLDER, { photos(READY, READY) + FILES }),
        "task-photos-kept" to task({ "" }, FOLDER, { photos(READY, READY) }, keys = false),
        "task-add" to over({ busy() }) { task, _ -> AddDetail(Adding(), task.files.where, NAMES) },
        "task-files-named" to task({ say("@설계", "@bericht") }, FOLDER),
        "task-skills-named" to task({ "$" }, FOLDER),
        "task-none-named" to task({ "$line \$xyz" }, FOLDER),
        "task-add-refused" to over({ busy() }) { task, _ -> AddDetail(Adding().apply { cameraRefused = true }, task.files.where) },
        "task-folders" to over({ busy() }) { task, _ -> FolderList(task.folders, task.folder, {}, onBrowse = {}) {} },
        "task-computers" to over({ several() }) { task, _ -> ComputerList(task) {} },
        "task-models" to over({ busy() }) { task, _ -> ModelPages(task.model, {}, {}) },
        "task-models-reading" to over({ busy() }) { _, _ -> ModelPages(ModelField(), {}, {}) },
        "task-models-failed" to over({ busy() }) { _, _ -> ModelPages(ModelField(ModelsRead.Failed), {}, {}) },
        "task-models-providers" to
            over({ busy() }) { _, _ -> ModelPages(ModelField(ModelsRead.Known(manyShown.manyModels), usual = ModelChoice("gone", "Claude Opus 5.6")), {}, {}) },
        "task-models-many" to
            over({ busy() }) { _, _ -> ModelPages(ModelField(ModelsRead.Known(manyShown.manyModels), ModelChoice("openrouter", "m20")), {}, {}) },
        "talk-models-refused" to over({ busy() }) { _, _ -> ModelPages(modelNow.copy(chosen = modelNow.usual, usual = null, refused = true), {}, {}) },
        "task-start" to over({ busy() }) { task, _ -> StartDetail(task.start!!, {}) },
        "talk-keys" to talk(keys = true) { talkWorking() },
        "talk-commands" to talk({ "/" }, keys = true) { commanded() },
        "talk-command" to talk({ "/com" }, keys = true) { commanded() },
        "talk-command-goal" to talk({ say("/goal 테스트가 모두 통과할 때까지", "/goal until all tests pass") }, keys = true) { commanded() },
        "talk-skill" to talk({ say("\$release-notes 0.21.0의 변경 내용을 정리해 줘", "\$release-notes for 0.21.0") }, keys = true) { talkDone() },
        "task-commands" to task({ "/" }, FOLDER),
        "talk-typed" to talk({ typed }, keys = true) { talkDone() },
        "talk-typed-near" to talk({ typed }, keys = true, cursor = 8) { talkDone() },
        "talk-model" to talk({ line }, keys = true) { talkWorking().copy(model = modelNow.copy(chosen = modelNow.usual, usual = null)) },
        "task-ultracode" to task({ line }, folder = LONG, model = { copy(ultracode = true) }) { several() },
        "talk-ultracode" to
            talk({ line }, keys = true) { talkWorking().copy(model = modelNow.copy(chosen = modelNow.usual, usual = null, ultracode = true)) },
        "talk-runs" to talk { talkRuns() },
        "talk-run-stop" to { shown, wide ->
            talk { talkRuns() }(shown, wide)
            Confirming(text(R.string.run_stop_ask), text(R.string.run_stop_what, shown.runName), text(R.string.stop), {}, {})
        },
        "find-archived" to { shown, _ ->
            val home = remember { shown.several() }
            FindScreen(remember { TextFieldState() }, home.computers, shown.findings().copy(next = mapOf("pc" to "2")), FindActions())
        },
        "find-said" to { shown, _ ->
            val home = remember { shown.several() }
            val typed = shown.say("릴리스", "Release")
            FindScreen(remember { TextFieldState(typed) }, home.computers, shown.findings().copy(words = typed, silent = setOf("laptop")), FindActions())
        },
        "find-nothing" to { shown, _ ->
            val home = remember { shown.calm() }
            FindScreen(remember { TextFieldState("xyz") }, home.computers, Findings(words = "xyz"), FindActions())
        },
        "rename" to { shown, wide ->
            talk { talkDone().copy(listed = true) }(shown, wide)
            Renaming(shown.say("릴리스 노트 자동 생성", "Release Notes automatisch erzeugen"), {}, {})
        },
        "talk-done" to talk { talkDone().copy(listed = true) },
        "goal-active" to goal { goalNow() },
        "goal-blocked" to
            goal {
                goalNow().copy(
                    state = GoalState.Blocked(say("테스트 서버에 접속할 수 없습니다. 주소를 알려 주세요.", "Der Testserver ist nicht erreichbar.")),
                    runsSince = null,
                )
            },
        "goal-reached" to goal { goalNow().copy(state = GoalState.Reached, runsSince = null) },
        "goal-form" to goal { null },
        "goal-line" to talk { talkWorking().run { copy(conversation = conversation?.run { copy(about = about?.copy(goal = goalNow())) }) } },
        "return-ask" to back { ReturnAsked("u1", backQuestion()) },
        "return-looking" to back { ReturnAsked("u1") },
        "return-refused" to back { ReturnAsked("u1", GoingBack.Refused(Told(Say("Couldn’t undo"), Say("the turn is still running")))) },
        "return-told" to talk { talkDone().copy(returns = ReturnAsked(told = backTold(), without = listOf("Quartalsbericht 2026.xlsx"))) },
        "return-waits" to talk { talkDone().copy(undo = PendingUndo("op", waits = true, told = backTold())) },
        "return-acts" to { _, _ ->
            Column(Modifier.fillMaxSize().background(Coy.colors.sheet).padding(20.dp), Arrangement.spacedBy(28.dp)) {
                Bubble("Go", emptyList()) { MessageActs("u1", "Go", returns = true, free = true, ReturnAsked(), ReturnActions()) }
                Bubble("Go", emptyList()) { MessageActs("u1", "Go", returns = true, free = true, ReturnAsked(branching = "u1"), ReturnActions()) }
                Bubble("Go", emptyList()) { MessageActs("u1", "Go", returns = false, free = true, ReturnAsked(), ReturnActions()) }
                Row {
                    BranchAct("e1", free = true, ReturnAsked(), ReturnActions())
                    BranchAct("e1", free = false, ReturnAsked(), ReturnActions())
                    BranchAct("e1", free = true, ReturnAsked(branching = "e1"), ReturnActions())
                }
            }
        },
        "changes-turn" to { shown, _ -> ChangesScreen(shown.turnShown(), ChangesActions()) },
        "changes-told" to { shown, _ -> ChangesScreen(shown.turnTold(), ChangesActions()) },
        "changes-project" to { shown, _ -> ChangesScreen(shown.projectShown(), ChangesActions()) },
        "changes-none" to { _, _ -> ChangesScreen(ChangesShown("main", emptyList(), text(R.string.no_project_changes)), ChangesActions()) },
        "home-archived" to { shown, wide ->
            val home = remember { shown.calm() }
            val archived = Archived(SessionRef("pc", "notes"), shown.say("릴리스 노트 자동 생성", "Release Notes automatisch erzeugen"))
            val screen = @Composable { HomeScreen(home, taskOf(home), HomeActions(), archived = archived) }
            if (wide) Panes(screen) { Beside() } else screen()
        },
        "talk-photos" to talk({ line }, keys = true) { talkWorking().copy(pieces = photos(READY, READY, Inside.State.Preparing).there()) },
        "talk-photos-files" to talk { talkDone().copy(pieces = (photos(READY, Inside.State.TooLarge) + FILES).there()) },
        "talk-photos-sent" to
            talk {
                val one = sent(line, photos(READY, READY, READY, Inside.State.Unreadable) + FILES[0], Outgoing.State.Going)
                talkDone().copy(outgoing = listOf(one))
            },
        "talk-photos-came" to { shown, _ ->
            // The computer has the middle one no more, and the last one is on its way.
            val computer = remember { Shots(Dispatchers.Unconfined) { at -> at.reference.toIntOrNull()?.let { photo(it).readBytes() } } }
            CompositionLocalProvider(LocalShots provides computer) {
                Column(Modifier.fillMaxSize().background(Coy.colors.sheet).padding(20.dp), Arrangement.spacedBy(28.dp)) {
                    Bubble(shown.line, listOf(FILES[1].name), pictures = listOf("1", "gone", "3", "4").map { ShotAt.There("pc", it) })
                    Bubble("", emptyList(), pictures = listOf(ShotAt.There("pc", "5")))
                    Bubble("", emptyList(), pictures = listOf(null))
                }
            }
        },
        "talk-photo-sent" to talk { talkDone().copy(outgoing = listOf(sent("", photos(READY), Outgoing.State.Waiting))) },
    )

private fun Shown.goalNow() = Goal(
    say("모든 테스트가 통과하고, 릴리스 노트가 한국어와 영어로 준비된다", "Alle Tests laufen durch, und die Release Notes sind auf Deutsch und Englisch fertig"),
    GoalState.Active,
    turns = 3,
    limitMs = 3 * 3_600_000L,
    usedMs = 725_000,
    runsSince = Shown.NOW,
)

private fun named(name: String, tag: String? = null) = Named(Say(name, own = true), tag?.let { Say(it) })

private fun Shown.backQuestion() = GoingBack.Ask(
    listOf(named("scripts/release-notes.mjs"), named("docs/releases/2026/v1.4.0-pre.3.ko.md", "Changed by hand")),
    emptyList(),
    emptyList(),
    listOf(
        WayBack(Say("Undo the conversation only"), Back.ConversationOnly("p")),
        WayBack(Say("Undo the files too"), Back.Undo("p", "t", true)),
    ),
)

private fun Shown.backTold() = Told(Say("Couldn’t undo"), Say("a file changed after this turn"), listOf(named("scripts/release-notes.mjs", "Changed by hand")))

/** The sheet of the question before a conversation goes back. */
private fun back(state: Shown.() -> ReturnAsked): Screen = over({ busy() }) { _, shown -> ReturnDetail(remember { shown.state() }, ReturnActions()) }

/** The sheet of a goal over the first page. */
private fun goal(state: Shown.() -> Goal?): Screen = over({ busy() }) { _, shown ->
    GoalDetail(remember { shown.state() }, GoalAround(there = true, rests = false), GoalActions(), {})
}

private val CHANGED =
    listOf(
        ChangedFile("scripts/release-notes.mjs", null, Became.Changed, 34, 6),
        ChangedFile("docs/releases/2026/v1.4.0-pre.3.ko.md", null, Became.Added, 58, 0),
        ChangedFile("docs/guide/설치와 업데이트.md", "docs/install.md", Became.Renamed, 2, 2),
        ChangedFile("assets/logo.png", null, Became.Changed, 0, 0, binary = true),
        ChangedFile("scripts/old-notes.mjs", null, Became.Deleted, 0, 121),
    )

private val LINES =
    Change(
        CHANGED[0].path,
        listOf(
            ChangedPart(
                CHANGED[0].path,
                true,
                listOf(
                    ChangedLine(LineKind.Same, 17, "const since = await lastTag();"),
                    ChangedLine(LineKind.Removed, 18, "const commits = await log(since);"),
                    ChangedLine(LineKind.Added, 18, "const commits = (await log(since)).filter((commit) => !commit.subject.startsWith('chore'));"),
                    ChangedLine(LineKind.Added, 19, "for (const language of ['ko', 'en']) {"),
                    ChangedLine(LineKind.Added, 20, "  await write(language, commits);"),
                    ChangedLine(LineKind.Added, 21, "}"),
                    ChangedLine(LineKind.Same, 22, ""),
                ),
            ),
        ),
        cut = false,
    )

private fun Shown.turnShown() = ChangesShown(
    say("릴리스 노트 자동 생성", "Release Notes automatisch erzeugen"),
    CHANGED.take(2),
    "",
    open = mapOf(CHANGED[0].path to Lines.Known(LINES)),
    undoing = Undoing(back = true, again = false, now = true),
)

private fun Shown.turnTold() = turnShown().copy(
    files = CHANGED.take(2).mapIndexed { at, file -> file.copy(undone = at == 0) },
    open = emptyMap(),
    undoing =
        Undoing(
            back = true,
            again = true,
            now = true,
            told =
                UndoTold(
                    true,
                    Say(
                        "Partly undone, and {{count}} files were left as they are",
                        mapOf("count" to "1"),
                    ),
                    files = listOf(CHANGED[1].path to Say("changed after this turn")),
                ),
        ),
)

/** A document and a picture have no lines, and lead to themselves. */
private fun Shown.projectShown() = ChangesShown(
    "local/release-notes",
    CHANGED + ChangedFile(say("docs/2026년 4분기 보고서.docx", "docs/Bericht 4. Quartal 2026.docx"), null, Became.Added, 0, 0, binary = true),
    "",
    leftOut = 12,
    open = mapOf(CHANGED[1].path to Lines.Known(null)),
)

private fun sent(text: String, files: List<Piece>, state: Outgoing.State) = Outgoing("o1", "pc", "notes", null, false, text, Shown.NOW, state, "o1", files)

private fun task(
    typed: Shown.() -> String = { "" },
    folder: String? = null,
    pieces: () -> List<Piece> = { emptyList() },
    keys: Boolean = true,
    model: ModelField.() -> ModelField = { this },
    state: Shown.() -> Home = { calm() },
): Screen = { shown, wide ->
    val home = remember { shown.state() }
    val all = remember { pieces().there() }
    val screen = @Composable { HomeScreen(home, taskOf(home, shown.typed(), folder, all, keys)?.let { it.copy(model = it.model.model()) }, HomeActions()) }
    val whole = @Composable { if (wide) Panes(screen) { Beside() } else screen() }
    if (keys) OverKeyboard(whole) else whole()
}

/** A sheet of the field for a new task, over the first page. */
private fun over(state: Shown.() -> Home, content: @Composable (TaskField, Shown) -> Unit): Screen = { shown, wide ->
    val home = remember { shown.state() }
    val task = taskOf(home, folder = FOLDER)!!
    val screen = @Composable { HomeScreen(home, task, HomeActions()) }
    if (wide) Panes(screen) { Beside() } else screen()
    Sheet { content(task, shown) }
}

/** A conversation at rest in which all commands can be given. */
private fun Shown.commanded() =
    talkDone().copy(usage = UsageAsked(compacts = true), listed = true, side = true, model = modelNow.copy(chosen = modelNow.usual, usual = null))

/** Markdown that is typed, with the cursor behind it. */
private val Shown.typed: String
    get() = say("이건 **굵은 글자**와 *기울임*, `npm test`, ~~지운 말~~입니다. src/*.rs는 그대로입니다.", "This is **bold**, *slanted*, `npm test` and ~~gone~~. src/*.rs stays.")

private fun talk(typed: Shown.() -> String = { "" }, keys: Boolean = false, cursor: Int? = null, state: Shown.() -> Talk): Screen = { shown, wide ->
    val talk = remember { shown.state() }
    val field = remember { shown.typed().let { TextFieldState(it, TextRange(cursor ?: it.length)) } }
    val home = remember { shown.homeNow() }
    val held = remember { Keys().apply { if (keys) want() } }
    val screen = @Composable { ConversationScreen(talk, field, TalkActions(back = {}.takeIf { !wide }, names = NAMES), keys = held) }
    val whole = @Composable { if (wide) Panes({ HomeScreen(home, taskOf(home), HomeActions(), chosen = shown.home) }, screen) else screen() }
    if (keys) OverKeyboard(whole) else whole()
}
