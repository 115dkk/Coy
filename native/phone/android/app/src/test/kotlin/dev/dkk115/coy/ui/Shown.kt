package dev.dkk115.coy.ui

import dev.dkk115.coy.core.AgentSteps
import dev.dkk115.coy.core.AmountKind
import dev.dkk115.coy.core.Attachment
import dev.dkk115.coy.core.Became
import dev.dkk115.coy.core.Change
import dev.dkk115.coy.core.ChangeLine
import dev.dkk115.coy.core.ChangedFile
import dev.dkk115.coy.core.Closing
import dev.dkk115.coy.core.ContextSize
import dev.dkk115.coy.core.ContextUse
import dev.dkk115.coy.core.ConversationState
import dev.dkk115.coy.core.CoreInfo
import dev.dkk115.coy.core.CoreOnly
import dev.dkk115.coy.core.Cores
import dev.dkk115.coy.core.Doing
import dev.dkk115.coy.core.Ending
import dev.dkk115.coy.core.Failure
import dev.dkk115.coy.core.FakeCore
import dev.dkk115.coy.core.FakeCore.Companion.far
import dev.dkk115.coy.core.FakeCore.Companion.file
import dev.dkk115.coy.core.FakeCore.Companion.sent
import dev.dkk115.coy.core.FakeCore.Companion.sentFile
import dev.dkk115.coy.core.FakeCore.Companion.stepItem
import dev.dkk115.coy.core.FakeCore.Companion.steps
import dev.dkk115.coy.core.FileItem
import dev.dkk115.coy.core.FileProblem
import dev.dkk115.coy.core.FileState
import dev.dkk115.coy.core.Hunk
import dev.dkk115.coy.core.Lasting
import dev.dkk115.coy.core.LineKind
import dev.dkk115.coy.core.LinkProblem
import dev.dkk115.coy.core.LinkState
import dev.dkk115.coy.core.ModelChoice
import dev.dkk115.coy.core.NoticeTone
import dev.dkk115.coy.core.Older
import dev.dkk115.coy.core.Paired
import dev.dkk115.coy.core.PhoneKey
import dev.dkk115.coy.core.PhoneUpdate
import dev.dkk115.coy.core.Plan
import dev.dkk115.coy.core.PlanAmount
import dev.dkk115.coy.core.PlanLimit
import dev.dkk115.coy.core.Question
import dev.dkk115.coy.core.Request
import dev.dkk115.coy.core.RequestKind
import dev.dkk115.coy.core.RowContent
import dev.dkk115.coy.core.RowEdit
import dev.dkk115.coy.core.RowItem
import dev.dkk115.coy.core.Run
import dev.dkk115.coy.core.RunState
import dev.dkk115.coy.core.Sender
import dev.dkk115.coy.core.SessionEdit
import dev.dkk115.coy.core.SessionItem
import dev.dkk115.coy.core.SideAnswerer
import dev.dkk115.coy.core.SideEdit
import dev.dkk115.coy.core.SideExchange
import dev.dkk115.coy.core.SideInfo
import dev.dkk115.coy.core.SideState
import dev.dkk115.coy.core.SideTrouble
import dev.dkk115.coy.core.SideWhy
import dev.dkk115.coy.core.StepItem
import dev.dkk115.coy.core.StepState
import dev.dkk115.coy.core.Steps
import dev.dkk115.coy.core.StepsPace
import dev.dkk115.coy.core.ToolState
import dev.dkk115.coy.core.TurnChanges
import dev.dkk115.coy.core.UsedUp
import dev.dkk115.coy.core.Verdict
import dev.dkk115.coy.core.WaitingMessage
import dev.dkk115.coy.core.WayOn
import dev.dkk115.coy.core.WaysOn
import dev.dkk115.coy.core.toModel
import dev.dkk115.coy.model.Ask
import dev.dkk115.coy.model.Asking
import dev.dkk115.coy.model.Asks
import dev.dkk115.coy.model.Cells
import dev.dkk115.coy.model.Decision
import dev.dkk115.coy.model.Fate
import dev.dkk115.coy.model.FoundTask
import dev.dkk115.coy.model.Handing
import dev.dkk115.coy.model.Home
import dev.dkk115.coy.model.ModelGroup
import dev.dkk115.coy.model.ModelName
import dev.dkk115.coy.model.Net
import dev.dkk115.coy.model.NoWay
import dev.dkk115.coy.model.Parcels
import dev.dkk115.coy.model.Passage
import dev.dkk115.coy.model.RequestRef
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.SideCells
import dev.dkk115.coy.model.Stage
import dev.dkk115.coy.model.Word
import dev.dkk115.coy.model.homeOf
import dev.dkk115.coy.model.state
import dev.dkk115.coy.store.Findings
import dev.dkk115.coy.store.Outgoing
import dev.dkk115.coy.store.Passing
import dev.dkk115.coy.store.Piece
import dev.dkk115.coy.telling.Note
import dev.dkk115.coy.ui.conversation.ShownPiece
import dev.dkk115.coy.ui.conversation.Talk
import dev.dkk115.coy.ui.conversation.WaysAsked
import dev.dkk115.coy.ui.conversation.sentShown
import dev.dkk115.coy.ui.files.FilesShown
import dev.dkk115.coy.ui.files.Share
import dev.dkk115.coy.ui.files.filesShown
import dev.dkk115.coy.ui.parts.SECRET_QUESTION
import dev.dkk115.coy.ui.settings.ComputerLine
import dev.dkk115.coy.ui.side.SideShown
import dev.dkk115.coy.ui.side.taskNow
import dev.dkk115.coy.words.listed
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import java.time.ZoneId
import java.time.ZonedDateTime
import dev.dkk115.coy.core.Agent as CoreAgent
import dev.dkk115.coy.core.Asks as CommandAsks
import dev.dkk115.coy.core.Choice as CoreChoice
import dev.dkk115.coy.model.Failure as ModelFailure
import dev.dkk115.coy.model.UsedUp as ModelUsedUp

/**
 * What the pictures show. Each state is told by a made-up core and taken in by the real [Cores], so that no picture shows what the app could
 * not know.
 */
class Shown(internal val korean: Boolean) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)
    private val pc = FakeCore()
    private val laptop = FakeCore()
    private var network = true
    val cores = Cores(scope, mayUseNetwork = { network }) { NOW }
    val home = SessionRef("pc", "notes")

    init {
        cores.add("pc", if (korean) "회사 PC" else "Büro-PC", lastThere = NOW - 3 * MINUTE, way = pc.way)
    }

    internal fun say(ko: String, de: String) = if (korean) ko else de

    private fun session(
        id: String,
        title: String,
        begins: String,
        folder: String?,
        minutes: Long,
        working: Boolean = false,
        asks: Boolean = false,
        question: Boolean = false,
    ) = SessionItem(id, title, begins, folder, NOW - minutes * MINUTE, working, asks, question)

    private val sessions =
        listOf(
            session(
                "notes",
                say("릴리스 노트 자동 생성", "Release Notes automatisch erzeugen"),
                "",
                "/home/mina/work/coy",
                0,
                working = true,
                asks = true,
            ),
            session("fonts", say("설정 화면 글꼴 정리", "Schriften in den Einstellungen aufräumen"), "", "/home/mina/work/coy", 1, working = true),
            session("flaky", say("가끔 실패하는 결제 테스트 원인 찾기", "Ursache des wackligen Zahlungstests finden"), "", "/home/mina/work/shop-api", 4, working = true),
            session(
                "import",
                say("CSV 가져오기 속도 개선", "CSV-Import beschleunigen"),
                say(
                    "10만 줄짜리 CSV를 가져올 때 40초가 걸립니다. 어디가 느린지 찾아서 줄여 주세요.",
                    "Der Import einer CSV mit 100.000 Zeilen dauert 40 Sekunden. Finde die langsame Stelle.",
                ),
                "/home/mina/work/shop-api",
                95,
            ),
            session(
                "report",
                say("3분기 보고서 표 다시 그리기", "Tabellen im Quartalsbericht neu zeichnen"),
                say("첨부한 엑셀의 표를 보고서 양식에 맞춰 다시 그려 주세요", "Zeichne die Tabellen aus der Excel-Datei im Stil des Berichts neu"),
                null,
                60 * 9,
            ),
            session(
                "docker",
                say("도커 이미지 크기 줄이기", "Docker-Image verkleinern"),
                say("이미지가 1.8GB입니다. 필요 없는 층을 빼 주세요.", "Das Image hat 1,8 GB. Entferne unnötige Schichten."),
                "/home/mina/work/shop-api",
                60 * 30,
            ),
            session(
                "types",
                say("타입스크립트 6으로 올리기", "Auf TypeScript 6 umstellen"),
                say("빌드가 깨지지 않게 단계별로 올려 주세요", "Stelle schrittweise um, ohne dass der Build bricht"),
                "/home/mina/work/web",
                60 * 24 * 5,
            ),
            session(
                "icons",
                say("다크 모드에서 아이콘이 안 보이는 문제", "Unsichtbare Symbole im dunklen Modus"),
                say("설정 화면 아이콘이 배경과 같은 색입니다", "Die Symbole haben dieselbe Farbe wie der Hintergrund"),
                "/home/mina/work/web",
                60 * 24 * 12,
            ),
        )

    private val command = "gh release create v1.4.0-pre.3 --prerelease --notes-file out/notes-ko.md"

    private fun approval(id: String = "r1", session: String = "notes", minutes: Long = 2) = Request(
        id,
        session,
        RequestKind.Tool("bash", command, Lasting.SESSION, null, null),
        say("노트를 확인했으니 시험판으로 게시합니다.", "Die Notizen sind geprüft und werden als Vorabversion veröffentlicht."),
        "/home/mina/work/coy",
        NOW - minutes * MINUTE,
        null,
    )

    private fun line(kind: LineKind, old: Int?, new: Int?, text: String) = ChangeLine(kind, old?.toUInt(), new?.toUInt(), text)

    /** An edit of one place whose lines are numbered, and one of which the core knows no more than the words. */
    private val edit =
        Change(
            "src/settings/fonts.rs",
            listOf(
                Hunk(
                    "src/settings/fonts.rs",
                    false,
                    listOf(
                        line(LineKind.CONTEXT, 96, 96, "impl FontChoice {"),
                        line(LineKind.CONTEXT, 97, 97, "    pub fn load(settings: &Settings) -> Self {"),
                        line(LineKind.REMOVED, 98, null, "        let family = settings.get(\"font.family\").unwrap_or(\"Pretendard\").to_owned();"),
                        line(LineKind.ADDED, null, 98, "        let family = settings.get(\"font.family\").filter(|name| installed(name));"),
                        line(LineKind.ADDED, null, 99, "        let family = family.unwrap_or(DEFAULT_FAMILY).to_owned();"),
                        line(LineKind.CONTEXT, 99, 100, "        Self { family, size: settings.size() }"),
                        line(LineKind.CONTEXT, 100, 101, "    }"),
                    ),
                ),
                Hunk(
                    "src/settings/mod.rs",
                    true,
                    listOf(
                        line(LineKind.REMOVED, 1, null, "const FAMILY: &str = \"Pretendard\";"),
                        line(LineKind.ADDED, null, 1, "pub(crate) const DEFAULT_FAMILY: &str = \"Pretendard\";"),
                    ),
                ),
            ),
            cut = true,
        )

    private fun edit() =
        Request("r3", "fonts", RequestKind.Tool("edit", "src/settings/fonts.rs", Lasting.ALWAYS, edit, null), null, "/home/mina/work/coy", NOW - MINUTE, null)

    private fun question(id: String = "q1", session: String = "flaky") = Request(
        id,
        session,
        RequestKind.Questions(
            listOf(
                Question(
                    say("테스트가 실제 시계에 의존합니다. 어떻게 고칠까요?", "Der Test hängt von der echten Uhr ab. Wie soll ich das beheben?"),
                    say("고칠 방법", "Lösung"),
                    listOf(
                        CoreChoice(
                            say("가짜 시계를 넣기", "Uhr einspeisen"),
                            say("테스트가 시간을 직접 움직입니다. 코드 세 곳을 고칩니다.", "Der Test stellt die Zeit selbst. Drei Stellen ändern sich."),
                        ),
                        CoreChoice(
                            say("기다리는 시간을 늘리기", "Länger warten"),
                            say("한 줄만 고치지만 느린 컴퓨터에서는 또 실패할 수 있습니다.", "Nur eine Zeile, kann auf langsamen Rechnern aber wieder scheitern."),
                        ),
                    ),
                    several = false,
                    recommended = 0u,
                ),
            ),
        ),
        null,
        "/home/mina/work/shop-api",
        NOW - 12 * MINUTE,
        null,
    )

    private fun questions() = Request(
        "q2",
        "flaky",
        RequestKind.Questions(
            listOf(
                (question().kind as RequestKind.Questions).questions[0],
                Question(
                    say("같은 문제가 있을 만한 테스트도 볼까요?", "Soll ich auch ähnliche Tests ansehen?"),
                    say("범위", "Umfang"),
                    listOf(
                        CoreChoice(say("결제 모듈", "Zahlungsmodul"), null),
                        CoreChoice(say("주문 모듈", "Bestellmodul"), null),
                        CoreChoice(say("알림 모듈", "Benachrichtigungen"), null),
                    ),
                    several = true,
                    recommended = null,
                ),
                Question(say("커밋을 나눌까요?", "Soll ich die Commits aufteilen?"), null, emptyList(), several = false, recommended = null),
            ),
        ),
        null,
        "/home/mina/work/shop-api",
        NOW - 12 * MINUTE,
        null,
    )

    private fun online(core: FakeCore = pc) = core.online()

    fun busy(): Home {
        online()
        pc.sessions(SessionEdit.Splice(0u, 0u, sessions), more = true)
        pc.tell(PhoneUpdate.Requests(listOf(approval(), question())))
        return homeNow()
    }

    /** Two tasks say how far they are, and a third keeps no list. */
    fun progress(): Home {
        online()
        val written = phases(done = 2, dropped = false).flatMap { it.second }.first { it.state == StepState.IN_HAND }.words
        val told = mapOf("notes" to far(2, 7, written), "flaky" to far(0, 12))
        val works = sessions.map { it.copy(working = it.working || it.id == "import", needsApproval = false, howFar = told[it.id]) }
        pc.sessions(SessionEdit.Splice(0u, 0u, works), more = true)
        return homeNow()
    }

    /** Nothing waits and one task runs whose conversation was read here a moment ago. */
    fun calm(): Home {
        online()
        val seen = SessionRef("pc", "import")
        cores.follow(SessionRef("pc", "fonts"))
        cores.follow(seen)
        pc.sessions(SessionEdit.Splice(0u, 0u, sessions.drop(1).filter { it.id != "flaky" }), more = true)
        pc.rows(
            "fonts",
            RowEdit.Splice(0u, 0u, listOf(person("u", "x"))),
            state = state(working = true, doing = Doing("tool-use", NOW - 125_000, null, false, null)),
        )
        pc.rows(
            "import",
            RowEdit.Splice(
                0u,
                0u,
                listOf(
                    reply(
                        "a",
                        say(
                            "가져오기가 40초에서 **3.2초**로 줄었습니다. 줄마다 커밋하던 것을 1,000줄씩 묶었습니다.",
                            "Der Import dauert statt 40 nur noch **3,2 Sekunden**. Gespeichert wird je 1.000 Zeilen.",
                        ),
                    ),
                ),
            ),
            state = state(working = false),
        )
        return homeNow()
    }

    fun several(): Home {
        busy()
        cores.add("laptop", say("집 노트북", "Laptop zu Hause"), lastThere = NOW - 42 * MINUTE, way = laptop.way)
        laptop.online()
        laptop.sessions(
            SessionEdit.Splice(
                0u,
                0u,
                listOf(session("blog", say("블로그 글 맞춤법 검사", "Rechtschreibung im Blog prüfen"), "", "/home/mina/blog", 44, working = true)),
            ),
        )
        laptop.away(attempt = 4)
        return homeNow().copy(computers = cores.computers.value.map { if (it.id == "laptop") it.copy(lastThere = NOW - 42 * MINUTE) else it })
    }

    fun away(attempt: Int = 3, problem: LinkProblem? = LinkProblem.Unreachable): Home {
        busy()
        pc.away(attempt, problem)
        return homeNow().let { home -> home.copy(computers = home.computers.map { it.copy(lastThere = NOW - 3 * MINUTE) }) }
    }

    fun empty(): Home {
        online()
        pc.sessions()
        return homeNow()
    }

    fun connecting(): Home = homeNow()

    fun loading(): Home {
        online()
        return homeNow()
    }

    /** The phone does not let the app into its network. The computer is one that was connected, and not a core over a cable. */
    fun hindered(): Home {
        network = false
        cores.remove("pc")
        cores.add("pc", say("회사 PC", "Büro-PC"), NOW - 42 * MINUTE, local = true, way = pc.way)
        return homeNow()
    }

    /** The key by which two computers knew the phone is lost. [pc]: neither of them has been connected again since. */
    fun keyGone(pc: Boolean = true): Home {
        several()
        for (core in listOfNotNull(this.pc.takeIf { pc }, laptop)) core.away(1, LinkProblem.Signer(PhoneKey.GONE))
        return homeNow()
    }

    val name get() = say("회사 PC", "Büro-PC")
    val gone get() = say("회사 PC에 연결할 수 없습니다", "Keine Verbindung zu Büro-PC möglich")
    val advice get() = say("컴퓨터가 켜져 있고 같은 네트워크에 있는지 확인하세요.", "Prüfen Sie, ob der Computer eingeschaltet und im selben Netzwerk ist.")
    val firstConnected get() = say("12월 23일", "23. Dez.")

    private val film = say("시연 영상.mp4", "Vorführung.mp4")
    private val voice = say("회의 녹음 12월 24일.m4a", "Besprechung 24. Dezember.m4a")

    /** What passes between the phone and the computer, as the library tells it. */
    fun passing(vararg files: FileItem, net: Net = Net.Free, asking: Asking = Asking.OnMobile, words: Map<String, Word> = emptyMap()) =
        Passing(mapOf("pc" to Parcels(files.map { it.toModel("pc") }, known = true)), asking, net, words)

    private fun moving(id: String, name: String, size: Long, held: Long, comes: Boolean = true, state: FileState = FileState.MOVING, minutes: Long = 1) =
        file(id, state, comes, name, size, held, at = NOW - minutes * MINUTE, session = "notes".takeIf { !comes })

    fun filesAsked() = passing(
        file(
            "f1",
            FileState.OFFERED,
            name = film,
            size = 1_240_000_000,
            agent = "import",
            at = NOW,
            note = say("새 화면 시연입니다.", "Die neue Ansicht in Aktion."),
        ),
        net = Net.Metered,
    )

    /** It came over Wi-Fi, and the person has left the house. */
    fun filesStopped() = passing(
        moving("f1", film, 1_240_000_000, 340_000_000),
        moving("f2", "coy-arm64-v8a.apk", 48_200_000, 0, state = FileState.WAITING),
        moving("f3", voice, 82_000_000, 12_000_000, comes = false),
        net = Net.Metered,
    )

    fun filesOffered() = passing(file("f1", FileState.OFFERED, name = "build.tar.zst", size = 310_000_000, at = NOW), asking = Asking.Always)

    fun filesMoving() = passing(moving("f1", film, 1_240_000_000, 340_000_000))

    fun filesUnheard() = passing(moving("f1", voice, 82_000_000, 0, comes = false, state = FileState.UNHEARD))

    fun filesMany() = passing(*Array(24) { moving("f$it", "IMG_20261224_1530$it.jpg", 4_200_000, if (it > 14) 4_100_000 else 0, comes = false) })

    /** The page of the files. */
    fun filesPage(all: Passing, there: Boolean = true): FilesShown {
        if (there) busy() else away()
        val shown = filesShown(all, homeNow().computers.first())
        return shown.copy(steady = shown.going.filter { it.stage == Stage.Moving }.associate { it.ref to 23_400_000L })
    }

    fun filesBusy() = passing(
        moving("f3", voice, 82_000_000, 12_000_000, comes = false, state = FileState.PAUSED),
        moving("f2", "coy-arm64-v8a.apk", 48_200_000, 0, state = FileState.WAITING),
        moving("f1", film, 1_240_000_000, 340_000_000, minutes = 2),
        file(
            "d1",
            FileState.DONE,
            name = "coy-0.3.21-arm64-v8a.apk",
            size = 47_900_000,
            place = "content://media/1",
            changedAt = NOW - 25 * MINUTE,
            agent = "types",
        ),
        file("d2", FileState.DONE, comes = false, name = "IMG_20261224_1102.jpg", size = 4_300_000, changedAt = NOW - 60 * 4 * MINUTE),
        file("d3", FileState.FAILED, name = "design-assets.zip", size = 6_100_000_000, why = FileProblem.NO_SPACE, changedAt = NOW - 60 * 26 * MINUTE),
        file("d4", FileState.REFUSED, name = "core-dump.bin", size = 9_000_000_000, changedAt = NOW - 60 * 24 * 3 * MINUTE),
    )

    fun filesAwaitWifi() = passing(
        moving("f1", film, 1_240_000_000, 340_000_000, state = FileState.WAITING),
        net = Net.Metered,
        words =
            mapOf("f1" to Word.WifiOnly),
    )

    /** Every reason, once for each way that it can happen in. */
    fun filesLost(comes: Boolean) = passing(
        *FileProblem.entries
            .filter { !comes || it !in setOf(FileProblem.NO_SESSION, FileProblem.NO_DOWNLOADS, FileProblem.TOO_OLD, FileProblem.REFUSED) }
            .map { file(it.name, FileState.FAILED, comes, it.name.lowercase() + ".zip", 5_000_000, why = it, changedAt = NOW - 5 * MINUTE) }
            .toTypedArray(),
    )

    fun filesNone() = passing()

    /** A file was picked and is on its way, one is there, and a message waits for a third. */
    fun talkPieces(): Talk {
        val files = passing(moving("p1", voice, 82_000_000, 23_000_000, comes = false), moving("p3", film, 1_240_000_000, 340_000_000, comes = false))
        val state = { piece: Piece -> piece.state(files.files["pc"], emptySet()) }
        val pieces = listOf(Piece("p1", voice), Piece("p2", "IMG_20261224_1102.jpg", landed = true)).map { ShownPiece(it, state(it)) }
        val waits =
            Outgoing(
                "o1",
                "pc",
                "notes",
                null,
                false,
                say("이 영상에서 자막을 뽑아 줘", "Schreib die Untertitel zu diesem Video"),
                NOW,
                Outgoing.State.Waiting,
                "o1",
                listOf(Piece("p3", film)),
            )
        return talkDone().let { it.copy(outgoing = listOf(waits), pieces = pieces, states = mapOf("p3" to state(Piece("p3", film)))) }
    }

    fun talkPieceLost(): Talk {
        val files = passing(file("p1", FileState.FAILED, comes = false, name = voice, why = FileProblem.UNREADABLE))
        val state = { piece: Piece -> piece.state(files.files["pc"], emptySet()) }
        val text = say("이 녹음을 글로 옮겨 줘", "Schreib diese Aufnahme ab")
        val lost = Outgoing("o1", "pc", "notes", null, false, text, NOW, Outgoing.State.Waiting, "o1", listOf(Piece("p1", voice)))
        return talkDone().let {
            it.copy(
                outgoing = listOf(lost),
                pieces = listOf(ShownPiece(Piece("p1", voice), state(Piece("p1", voice)))),
                states =
                    mapOf("p1" to state(Piece("p1", voice))),
            )
        }
    }

    /** What another app shares, over the first screen of the phone. */
    fun share(count: Int = 1, downloads: Boolean = false, metered: Boolean = false, away: Boolean = false): Share {
        val home =
            if (away) {
                away()
            } else if (count > 1) {
                several()
            } else {
                busy()
            }
        val computer = home.computers.first()
        val size =
            if (count == 0) {
                null
            } else if (count == 1) {
                82_000_000L
            } else {
                count * 4_200_000L
            }
        return Share(count, voice.takeIf { count == 1 }, size, home.computers, computer, computer.sessions.first().takeIf { !downloads }, metered)
    }

    val fonts get() = sessions[1].title

    val shareWords get() = say("이 녹음을 글로 옮겨 줘", "Schreib diese Aufnahme bitte ab")

    fun lines() = listOf(ComputerLine("a", name, say("연결됨", "Verbunden")), ComputerLine("b", say("집 노트북", "Laptop zu Hause"), gone))

    val paired get() = Paired("pc", "a1", computer.name, NOW)

    fun ended(why: Closing): Home {
        pc.tell(PhoneUpdate.Link(LinkState.Closed(why)))
        return homeNow()
    }

    fun decided(): Home {
        busy()
        pc.onAnswer = { FakeCore.forever() }
        cores.decide(RequestRef("pc", "r1"), Decision.Allow)
        pc.away()
        return homeNow().let { home -> home.copy(computers = home.computers.map { it.copy(lastThere = NOW - 3 * MINUTE) }) }
    }

    fun starting(): Home {
        val home = calm()
        fun task(state: Outgoing.State, text: String) = Outgoing("t$state", "pc", null, null, true, text, NOW, state, name = "t$state")
        return home.copy(
            starting =
                listOf(
                    task(Outgoing.State.Going, say("어제 올린 PR 리뷰를 읽고 답변 초안을 써 주세요", "Lies das Review zu meinem PR und entwirf Antworten")),
                    task(Outgoing.State.Refused, say("README 영어판을 만들어 주세요", "Erstelle eine englische README")),
                ),
        )
    }

    fun homeNow() = homeOf(cores.computers.value, cores.fates.value, emptyList())

    private fun person(id: String, text: String, vararg attached: String, from: Sender? = null) =
        RowItem(id, NOW - 6 * MINUTE, RowContent.Person(text, listOf("n$id"), attached.map { Attachment(it, "", null) }, true, emptyList(), from))

    private fun reply(id: String, text: String) = RowItem(id, NOW - 2 * MINUTE, RowContent.Reply(text, true))

    private fun tool(
        id: String,
        name: String,
        label: String,
        summary: String,
        state: ToolState = ToolState.DONE,
        outcome: String? = null,
        body: String? = null,
        agent: CoreAgent? = null,
        verdict: Verdict? = null,
    ) = RowItem(
        id,
        NOW,
        RowContent.Tool(
            name,
            label,
            summary,
            false,
            state,
            outcome,
            body,
            if (state ==
                ToolState.RUNNING
            ) {
                NOW - 12_000
            } else {
                null
            },
            verdict,
            agent,
        ),
    )

    private fun end(id: String, ending: Ending = Ending.DONE, ms: Long = 134_000, files: Int = 0, failure: Failure? = null) =
        RowItem(id, NOW - 2 * MINUTE, RowContent.TurnEnd(ending, ms.toULong(), null, turnChanges.takeIf { files > 0 }, failure))

    private val turnChanges =
        TurnChanges(
            "c1",
            listOf(
                ChangedFile("scripts/release-notes.mjs", null, Became.CHANGED, 34u, 6u, false, false),
                ChangedFile("docs/releases/2026/v1.4.0-pre.3.ko.md", null, Became.ADDED, 58u, 0u, false, false),
            ),
            canUndo = true,
            canReapply = false,
        )

    private fun state(working: Boolean = false, doing: Doing? = null, waiting: List<WaitingMessage> = emptyList(), runs: List<Run> = emptyList()) =
        ConversationState(
            null,
            null,
            sessions[0].title,
            working,
            doing,
            waiting,
            "anthropic-oauth",
            "claude-opus-5-6",
            "high",
            use,
            plan,
            null,
            runs,
            older = Older.NOTHING,
        )

    // What a conversation uses, as the library tells it.

    private var use: ContextUse? = ContextUse("68k", "200k", 34u, false, emptyList(), null, byPlan = true, compacts = true)

    private fun limit(hours: Long, left: Int, minutes: Long, vararg models: String) =
        PlanLimit(hours * 60 * MINUTE, "", models.toList(), left.toUInt(), nearlyUsedUp = left <= 10, resetsAt = NOW + minutes * MINUTE)

    private var plan: Plan? =
        Plan(
            listOf(limit(5, 62, 134), limit(168, 45, 76 * 60), limit(168, 29, 76 * 60, "Fable")),
            listOf(PlanAmount(AmountKind.CREDITS, "\$12.50")),
            NOW - MINUTE,
        )

    private fun size(tokens: Long, said: String, tight: Boolean = false, chosen: Boolean = false) =
        ContextSize(tokens, said, byDefault = tokens == 500_000L, chosen, tight)

    private val sizes =
        listOf(
            size(200_000, "200k", tight = true),
            size(300_000, "300k", tight = true),
            size(500_000, "500k", chosen = true),
            size(750_000, "750k"),
            size(1_000_000, "1M"),
        )

    /** A plan with everything that it can have. */
    fun talkPlan(): Talk {
        use = ContextUse("310k", "500k", 62u, false, sizes, null, byPlan = true, compacts = true)
        return talkDone()
    }

    /** One that is nearly used up, as it was heard some time ago, with a larger context from the next message on. */
    fun talkLow(): Talk {
        use = ContextUse("172k", "200k", 86u, nearlyFull = true, sizes.map { it.copy(chosen = it.said == "1M") }, "1M", byPlan = true, compacts = true)
        val limits = listOf(limit(5, 7, 41), limit(168, 36, 76 * 60), limit(168, 0, 76 * 60, "Fable"))
        plan = Plan(limits, listOf(PlanAmount(AmountKind.CREDITS, null)), NOW - 47 * MINUTE)
        return talkDone()
    }

    fun talkKey(): Talk {
        use = ContextUse("41k", "256k", 16u, false, emptyList(), null, false, true)
        plan = Plan(emptyList(), listOf(PlanAmount(AmountKind.BALANCE, "\$8.42")), NOW)
        return talkDone()
    }

    fun talkLocal(): Talk {
        use = ContextUse("9k", "32k", 28u, false, emptyList(), null, false, true)
        plan = null
        return talkDone()
    }

    private val build = "coy-0.3.22-arm64-v8a.apk"
    private val symbols = say("디버그 기호.zip", "Debugsymbole.zip")

    /** What an agent has sent, and what the phone knows of it. */
    private fun talkSent(card: RowItem, all: Passing = passing(), steady: Long? = null): Talk {
        online()
        val asked = person("u1", say("새 빌드와 시연 영상을 휴대폰으로 보내 주세요.", "Schick mir den neuen Build und das Video aufs Smartphone."))
        val answer = reply("a1", say("보냈습니다. 빌드에는 서명이 되어 있습니다.", "Gesendet. Der Build ist bereits signiert."))
        val talk = talk(listOf(asked, steps[1], card, answer, end("e1")), state(working = false))
        val ids = (card.content as RowContent.Sent).files.mapNotNullTo(HashSet()) { it.transfer }
        return talk.copy(sent = sentShown(all, { steady.takeIf { _ -> it.stage == Stage.Moving } }, talk.computer, ids))
    }

    private val two get() = sent("s1", sentFile(build, "f2", size = 48_200_000), sentFile(film, "f1", size = 1_240_000_000))

    /** An automation ran twice, and an agent of another conversation has written. */
    fun talkSenders(): Talk {
        online()
        val watch = say("새 이슈를 살펴보고 급한 것만 알려 주세요.", "Sieh die neuen Issues durch und melde nur dringende.")
        val asked = say("릴리스 노트 초안을 검토해 주세요. 파일은 docs/notes.md입니다.", "Prüfe bitte den Entwurf der Versionshinweise in docs/notes.md.")
        val title = say("릴리스 노트 자동 생성", "Versionshinweise automatisch erzeugen")
        val rows =
            listOf(
                person("u1", watch, from = Sender.Automation),
                RowItem("a1", NOW, RowContent.NothingNew),
                end("e1", ms = 9_000),
                person("u2", asked, from = Sender.Session("notes", title)),
                reply("a2", say("검토했습니다. 고칠 곳은 없습니다.", "Geprüft. Es gibt nichts zu ändern.")),
                end("e2"),
                person("u3", asked, from = Sender.Session("other", null)),
            )
        return talk(rows, state(working = false))
    }

    /** One is there, and the other on its way. */
    fun sentMoving() = talkSent(
        two,
        passing(
            moving("f1", film, 1_240_000_000, 340_000_000),
            file("f2", FileState.DONE, name = build, size = 48_200_000, place = "content://media/1", changedAt = NOW - MINUTE),
        ),
        steady = 23_400_000,
    )

    /** On mobile data the person is asked right there. */
    fun sentAsked() = talkSent(two, passing(offered("f1", film, 1_240_000_000), offered("f2", build, 48_200_000), net = Net.Metered))

    private fun offered(id: String, name: String, size: Long) = file(id, FileState.OFFERED, name = name, size = size, at = NOW)

    /** Paused, waiting for Wi-Fi, failed, refused. */
    fun sentHeld() = talkSent(
        sent("s1", sentFile(film, "f1"), sentFile(build, "f2"), sentFile(symbols, "f3"), sentFile("core.bin", "f4")),
        passing(
            moving("f1", film, 1_240_000_000, 340_000_000, state = FileState.PAUSED),
            moving("f2", build, 48_200_000, 0, state = FileState.WAITING),
            file("f3", FileState.FAILED, name = symbols, size = 6_100_000_000, why = FileProblem.NO_SPACE, changedAt = NOW - 4 * MINUTE),
            file("f4", FileState.REFUSED, name = "core.bin", size = 9_000_000_000, changedAt = NOW - 3 * MINUTE),
            net = Net.Metered,
            words = mapOf("f2" to Word.WifiOnly),
        ),
    )

    /** What was not sent, for each kind of reason, and one that the computer has forgotten. */
    fun sentKept() = talkSent(
        sent(
            "s1",
            sentFile(".env", kept = "declined", size = null),
            sentFile("dist", kept = "folder", size = null),
            sentFile(build, "gone", size = 48_200_000),
        ),
    )

    fun sentElsewhere() = talkSent(
        sent(
            "s1",
            sentFile(build, "f2", size = 48_200_000),
            sentFile("dist", kept = "folder", size = null),
            here = false,
            phone = say("갤럭시 탭", "Galaxy Tab"),
        ),
    )

    /** More than a card names at once. */
    fun sentMany() = talkSent(
        sent("s1", *Array(9) { sentFile("screen-$it.png", "f$it", size = 340_000) }),
        passing(*Array(9) { file("f$it", FileState.DONE, name = "screen-$it.png", size = 340_000, place = "content://media/$it", changedAt = NOW - MINUTE) }),
    )

    /** Files that the person has sent, in the message that speaks of them. */
    fun talkNamed(): Talk {
        online()
        val text = shareWords + "\n\n`./$voice`\n`./IMG_20261224_1102.jpg`"
        val answer = reply("a1", say("녹음을 `recording.md`로 옮겨 적었습니다.", "Die Aufnahme steht jetzt in `recording.md`."))
        return talk(listOf(person("u1", text), answer, end("e1")), state(working = false))
    }

    fun requestSecret() = ask(
        Request(
            "s1",
            "notes",
            RequestKind.Tool("send_to_phone", "/home/mina/work/coy/.env\n/home/mina/work/coy/keys/release.p12", null, null, "Pixel 9"),
            SECRET_QUESTION,
            "/home/mina/work/coy",
            NOW - MINUTE,
            null,
        ),
        "notes",
    )

    /** What an agent is about to post from a page. */
    fun requestPage() = ask(
        Request(
            "p1",
            "notes",
            RequestKind.Tool(
                "browser:send",
                "https://forum.example.com/t/218/reply\n" + say("답글: 0.20.0에서 고쳐졌습니다. 업데이트한 뒤 다시 시도해 보세요.", "Antwort: In 0.20.0 behoben."),
                Lasting.SESSION,
                null,
                null,
            ),
            say("문의 글에 답글을 올립니다.", "Antwortet auf die Anfrage."),
            null,
            NOW - MINUTE,
            null,
        ),
        "notes",
    )

    private fun talk(rows: List<RowItem>, state: ConversationState, outgoing: List<Outgoing> = emptyList()): Talk {
        listed()
        cores.follow(home)
        pc.rows("notes", RowEdit.Splice(0u, 0u, rows), state = state)
        return talkNow(outgoing)
    }

    private fun talkNow(outgoing: List<Outgoing> = emptyList()): Talk {
        val now = homeNow()
        val conversation = cores.conversation(home).value
        return Talk(
            title = conversation.about?.title ?: sessions[0].title,
            computer = now.computers.first(),
            folder = "/home/mina/work/coy",
            several = false,
            conversation = conversation,
            cells = Cells().of(conversation),
            outgoing = outgoing,
            asks = now.waiting.filter { it.request.session == home },
        )
    }

    private val ask =
        say(
            "마지막 태그 이후 바뀐 것을 모아서 릴리스 노트 초안을 써 주세요. 한국어와 영어로요.",
            "Sammle, was sich seit dem letzten Tag geändert hat, und entwirf Release Notes auf Deutsch und Englisch.",
        )

    private val steps =
        listOf(
            RowItem(
                "think",
                NOW,
                RowContent.Thought(
                    say("태그와 커밋 범위를 먼저 확인합니다", "Zuerst Tags und Commits ansehen"),
                    say("태그와 커밋 범위를 **먼저** 확인합니다.", "Zuerst **Tags** und Commits ansehen."),
                    false,
                ),
            ),
            tool(
                "t1",
                "bash",
                "Ran 1 command",
                "git log --oneline v1.3.2..HEAD",
                outcome = "Exit 0 \u00b7 1s",
                body = "a81f3c2 feat(phone): pair over the same door\n4c20b1e fix(core): keep the draft of a stopped turn\n0d9a7f4 docs: releases",
            ),
            tool("t2", "read", "Read 3 files", "changelog/README.md, changelog/ko/1.3.2.md, …", outcome = "312 lines"),
            tool("t3", "grep", "Searched 1 pattern", "BREAKING CHANGE", outcome = "2 matches in 2 files"),
        )

    private val answer =
        say(
            """
            초안을 `out/notes-ko.md`와 `out/notes-en.md`에 썼습니다. 마지막 태그 이후 커밋 **46개** 가운데 사용자에게 보이는 변경은 9개입니다.

            ## 새 기능

            - 휴대폰에서 대화를 이어 가고 새 작업을 시작할 수 있습니다.
            - 중지한 메시지가 입력창으로 돌아옵니다.

            ## 확인할 점

            1. **설정 파일 위치**가 바뀌었습니다. 이전 위치는 다음 버전까지만 읽습니다.
            2. `--json` 출력에 `elapsed_ms`가 추가됩니다.

            | 구분 | 커밋 | 노트에 넣음 |
            | --- | ---: | ---: |
            | 기능 | 12 | 6 |
            | 수정 | 21 | 3 |
            | 문서 | 13 | 0 |

            초안을 다시 만들려면 이렇게 실행합니다.

            ```bash
            # 한국어와 영어를 함께 만듭니다
            npm run notes -- --since v1.3.2 --lang ko,en --out out/
            ```
            """,
            """
            Die Entwürfe liegen in `out/notes-de.md` und `out/notes-en.md`. Von **46 Commits** seit dem letzten Tag betreffen 9 die Benutzer.

            ## Neu

            - Gespräche lassen sich auf dem Smartphone fortsetzen.
            - Eine angehaltene Nachricht kommt ins Eingabefeld zurück.

            ## Zu prüfen

            1. Der **Ort der Einstellungsdatei** hat sich geändert. Der alte wird nur noch bis zur nächsten Version gelesen.
            2. Die Ausgabe von `--json` enthält jetzt `elapsed_ms`.

            | Art | Commits | In den Notizen |
            | --- | ---: | ---: |
            | Funktionen | 12 | 6 |
            | Korrekturen | 21 | 3 |

            ```bash
            # Erzeugt beide Sprachen
            npm run notes -- --since v1.3.2 --lang de,en --out out/
            ```
            """,
        ).trimIndent()

    fun talkDone(): Talk = ended(state(working = false))

    /** The context was emptied, and the conversation has gone on from there. */
    fun talkCleared(): Talk {
        online()
        pc.sessions(SessionEdit.Splice(0u, 0u, sessions))
        val rows =
            listOf(
                person("u1", ask),
                reply("a1", answer),
                end("e1", files = 2),
                RowItem("c1", NOW - MINUTE, RowContent.Cleared),
                person("u2", say("테스트가 왜 느린지 찾아 주세요.", "Finde heraus, warum die Tests langsam sind.")),
            )
        return talk(rows, state(working = true))
    }

    fun Talk.damaged(damage: dev.dkk115.coy.model.Damage): Talk = copy(conversation = conversation?.let { it.copy(about = it.about?.copy(damage = damage)) })

    /** Nothing runs but a summary of what was said, which the person has asked for. */
    fun talkCompacting(): Talk = ended(state(working = true, doing = Doing("compacting", NOW - 12_000, null, false, null)))

    private fun ended(state: ConversationState): Talk {
        online()
        pc.sessions(SessionEdit.Splice(0u, 0u, sessions))
        return talk(listOf(person("u1", ask)) + steps + listOf(reply("a1", answer), end("e1", files = 2)), state)
    }

    fun talkWorking(): Talk {
        online()
        val rows =
            listOf(person("u1", ask)) + steps +
                listOf(
                    reply(
                        "a1",
                        say(
                            "커밋 46개를 읽었습니다. 사용자에게 보이는 변경만 골라 두 언어로 씁니다.",
                            "46 Commits gelesen. Ich wähle aus, was Benutzer betrifft, und schreibe in zwei Sprachen.",
                        ),
                    ),
                    tool("t4", "agent", "Spawn Writer", "", ToolState.RUNNING, agent = CoreAgent("Writer", say("영어판", "Englisch"), "sub1")),
                    tool("t5", "write", "Created 1 file", "out/notes-ko.md", outcome = "+84 lines"),
                    tool("t6", "bash", "Running 1 command", "npm run notes:lint -- out/notes-ko.md", ToolState.RUNNING),
                )
        return talk(
            rows,
            state(
                working = true,
                doing = Doing("tool-use", NOW - 125_000, null, false, null),
                waiting = listOf(WaitingMessage("w1", say("날짜는 넣지 말아 주세요", "Bitte ohne Datum"))),
            ),
        )
    }

    /** What was found at two computers, and what lies in their archives. */
    fun findings(): Findings {
        fun one(at: Int, computer: String, ko: String, de: String, folder: String, archived: Boolean, passage: Passage? = null) =
            FoundTask(SessionRef(computer, "found$at"), say(ko, de), "", "/w/$folder", NOW - at * 26 * 60 * MINUTE, archived, passage)
        val said = say("마지막 태그 이후 커밋을 모아 릴리스 노트 초안을 만들었습니다.", "Aus den Commits seit dem letzten Tag habe ich die Release Notes entworfen.")
        val asked = say("릴리스 태그는 직접 만들게요. 노트만 써 주세요.", "Den Release-Tag setze ich selbst. Schreib nur die Notes.")
        return Findings(
            said =
                listOf(
                    one(1, "pc", "릴리스 노트 자동 생성", "Release Notes automatisch erzeugen", "coy", false, Passage(said, byPerson = false)),
                    one(9, "laptop", "버전 번호 규칙 정하기", "Regeln für Versionsnummern", "coy", true, Passage(asked, byPerson = true)),
                ),
            archived =
                listOf(
                    one(3, "pc", "로그인 화면 다시 그리기", "Anmeldeseite neu zeichnen", "shop-api", true),
                    one(9, "laptop", "버전 번호 규칙 정하기", "Regeln für Versionsnummern", "coy", true),
                    one(40, "pc", "오래된 의존성 정리", "Alte Abhängigkeiten aufräumen", "web", true),
                ),
        )
    }

    val runName get() = say("릴리스 노트 교차 확인", "Release Notes gegenprüfen")

    /** The turn is over, and two scripts of the model's go on. */
    fun talkRuns(): Talk {
        online()
        val runs =
            listOf(
                Run("r1", runName, RunState.RUNNING, say("커밋 읽기", "Commits lesen"), 5u, 1u, 12u, NOW - 125_000),
                Run("r2", say("깨진 링크 찾기", "Defekte Links suchen"), RunState.RUNNING, null, 0u, 0u, 0u, NOW - 4_000),
            )
        return talk(listOf(person("u1", ask), reply("a1", say("두 실행이 끝나면 정리하겠습니다.", "Ich fasse zusammen, sobald beide fertig sind."))), state(runs = runs))
    }

    // The steps that an agent has set itself, as the library tells them.

    private fun phases(done: Int, dropped: Boolean): Array<Pair<String?, List<StepItem>>> {
        var at = 0

        fun step(words: String, note: String? = null): StepItem {
            val state =
                if (at < done) {
                    StepState.DONE
                } else if (at == done) {
                    StepState.IN_HAND
                } else {
                    StepState.OPEN
                }
            at += 1
            return stepItem(words, state, note)
        }
        val gather =
            listOf(
                step(say("마지막 태그 이후의 커밋 읽기", "Commits seit dem letzten Tag lesen"), say("46개", "46 Stück")),
                step(say("사용자에게 보이는 변경 고르기", "Änderungen auswählen, die Benutzer bemerken")),
            )
        val write =
            listOf(
                step(
                    say("한국어판 초안 쓰기", "Deutsche Fassung entwerfen"),
                    say("새 기능 여섯 가지와 고친 문제 아홉 가지를 나누어 적습니다", "Sechs neue Funktionen und neun behobene Fehler, getrennt aufgeführt"),
                ),
                step(say("영어판을 같은 순서로 맞추기", "Englische Fassung in derselben Reihenfolge schreiben")),
                step(say("문체와 링크 검사하기", "Stil und Links prüfen")),
            )
        val no =
            stepItem(
                say("스크린샷 새로 찍기", "Neue Bildschirmfotos aufnehmen"),
                StepState.DROPPED,
                say("지난 판에서 바뀐 화면이 없습니다", "Seit der letzten Version hat sich kein Bildschirm geändert"),
            )
        val publish =
            listOf(
                step(say("버전 번호 올리기", "Versionsnummer erhöhen")),
                step(say("시험판으로 게시하고 내려받는 링크 확인하기", "Als Vorabversion veröffentlichen und Download-Link prüfen")),
            )
        return arrayOf(
            say("변경 모으기", "Änderungen sammeln") to gather,
            say("릴리스 노트 쓰기", "Release Notes schreiben") to write,
            say("게시", "Veröffentlichen") to listOf(no).filter { dropped } + publish,
        )
    }

    private val beside =
        listOf(
            AgentSteps("Writer", far(1, 3, say("영어판 제목 줄이기", "Englische Überschriften kürzen")), waits = false),
            AgentSteps("Reviewer", null, waits = false),
        )

    private fun talkSteps(steps: Steps, working: Boolean, asks: Boolean = false): Talk {
        online()
        val far = steps.howFar.takeIf { working }
        pc.sessions(SessionEdit.Splice(0u, 0u, listOf(sessions[0].copy(working = working, needsApproval = asks, howFar = far)) + sessions.drop(1)))
        if (asks) pc.tell(PhoneUpdate.Requests(listOf(approval())))
        val doing = Doing("tool-use", NOW - 125_000, null, false, null)
        val said = say("커밋 46개를 읽었습니다. 사용자에게 보이는 변경만 골라 두 언어로 씁니다.", "46 Commits gelesen. Ich wähle aus, was Benutzer betrifft, und schreibe in zwei Sprachen.")
        val rows =
            listOf(person("u1", ask)) + this.steps +
                if (working) {
                    listOf(
                        reply("a1", said),
                        tool("t5", "write", "Created 1 file", "out/notes-ko.md", outcome = "+84 lines"),
                    )
                } else {
                    listOf(reply("a1", answer), end("e1"))
                }
        return talk(rows, state(working, doing.takeIf { working && !asks }).copy(steps = steps))
    }

    /** Two of seven are done, in three phases, with one that was dropped and two agents beside. */
    fun talkSteps(pace: StepsPace = StepsPace.GOES_ON, asks: Boolean = false): Talk {
        val now = if (asks) StepsPace.RESTS else pace
        val steps = steps(*phases(done = 2, dropped = true), pace = now, agents = beside.takeIf { now == StepsPace.GOES_ON }.orEmpty())
        return talkSteps(steps, working = pace == StepsPace.GOES_ON, asks)
    }

    fun talkStepsDone() = talkSteps(steps(*phases(done = 7, dropped = false), pace = StepsPace.FINISHED), working = false)

    fun talkStepsAway(): Talk {
        val talk = talkSteps()
        pc.away(attempt = 3)
        return talkNow().let { it.copy(cells = talk.cells, computer = it.computer?.copy(lastThere = NOW - 3 * MINUTE)) }
    }

    /** Many steps without phases, and a long one in hand. */
    fun talkStepsLong(): Talk {
        val screens =
            say(
                "홈,대화,사용량,단계,허용 요청,질문,파일,보내기,받기,설정,컴퓨터,연결,잠금,알림",
                "Startseite,Gespräch,Verbrauch,Schritte,Freigaben,Fragen,Dateien,Senden,Empfangen,Einstellungen,Computer,Verbindung,Sperre,Mitteilungen",
            ).split(',')
        val all =
            screens.mapIndexed { at, name ->
                when {
                    at < 5 -> {
                        stepItem(say("$name 화면에서 글자 크기 확인하기", "Schriftgröße prüfen: $name"), StepState.DONE)
                    }

                    at == 5 -> {
                        stepItem(
                            say(
                                "바꾼 글자 크기를 질문 화면과 그 미리 보기에도 똑같이 반영하기",
                                "Geänderte Schriftgröße auch auf dem Bildschirm mit den Fragen und in dessen Vorschau übernehmen",
                            ),
                            StepState.IN_HAND,
                        )
                    }

                    else -> {
                        stepItem(say("$name 화면에서 글자 크기 확인하기", "Schriftgröße prüfen: $name"))
                    }
                }
            }
        return talkSteps(steps(null to all), working = true)
    }

    // The side chat of the same conversation.

    private val luna = SideAnswerer(ModelChoice("openai-oauth", "gpt-6-luna", null), "GPT-6 Luna")

    private fun exchange(id: String, question: String, answer: String, state: SideState = SideState.DONE, trouble: SideTrouble? = null) =
        SideExchange(id, question, NOW - MINUTE, answer, state, trouble, luna.name)

    private val whyThis =
        exchange(
            "x1",
            say("왜 changelog 폴더를 봤어?", "Warum hast du in den Ordner changelog geschaut?"),
            say(
                "이전 노트의 **순서와 말투**를 맞추기 위해서입니다. `changelog/ko/1.3.2.md`를 본보기로 삼았습니다.",
                "Um **Reihenfolge und Ton** der alten Notizen zu treffen. Vorbild war `changelog/ko/1.3.2.md`.",
            ),
        )

    private val howFar =
        exchange(
            "x2",
            say("얼마나 됐어?", "Wie weit ist es?"),
            say(
                """
                일곱 단계 가운데 두 단계가 끝났습니다.

                | 단계 | 상태 |
                | --- | --- |
                | 변경 모으기 | 끝남 |
                | 노트 쓰기 | 진행 중 |
                | 게시 | 아직 |
                """,
                """
                Zwei von sieben Schritten sind fertig.

                | Schritt | Stand |
                | --- | --- |
                | Änderungen sammeln | fertig |
                | Notizen schreiben | läuft |
                | Veröffentlichen | offen |
                """,
            ).trimIndent(),
        )

    private val noDate =
        exchange(
            "x3",
            say("커밋은 했어?", "Ist schon etwas committet?"),
            say(
                "기록에는 그 내용이 없습니다. 에이전트에게 이렇게 말해 보세요: \"초안을 커밋해 주세요.\"",
                "Davon steht nichts im Verlauf. Sagen Sie dem Agenten: „Committe bitte den Entwurf.“",
            ),
        )

    private val info = SideInfo(null, isRead = true, supported = true, null, luna, null, null, cached = false)

    /** [task]: what the agent is at meanwhile. */
    private fun side(vararg exchanges: SideExchange, info: SideInfo = this.info, refused: String? = null, task: () -> Talk = ::talkSteps): SideShown {
        val talk = task()
        cores.watchSideChat(home)
        pc.tell(PhoneUpdate.SideChat("notes", true, listOf(SideEdit.Splice(0u, 0u, exchanges.toList())), info))
        if (refused != null) pc.tell(PhoneUpdate.SideRefused("notes", refused, SideTrouble(SideWhy.TOO_LONG, null)))
        val chat = cores.sideChat(home).value
        return SideShown(
            talk.title,
            talk.computer,
            chat,
            SideCells().of(chat),
            taskNow(checkNotNull(talk.conversation), talk.computer?.sessions?.find { it.ref == home }, talk.asks),
        )
    }

    fun sideEmpty() = side()

    fun sideThree() = side(whyThis, howFar, noDate, info = info.copy(tokens = "37.5k", cached = true))

    fun sideStreaming(): SideShown {
        val begun = say("일곱 단계 가운데 두 단계가 끝났고, 지금은 한국어판 초안을", "Zwei von sieben Schritten sind fertig, gerade entsteht der")
        return side(whyThis, howFar.copy(answer = begun, state = SideState.RUNNING))
    }

    fun sideSending() = side(whyThis, info = info.copy(sending = howFar.question))

    fun sideFailed(): SideShown {
        val said = "401 Incorrect API key provided: sk-...9f2a. You can find your API key in the settings of the provider."
        return side(
            howFar.copy(answer = say("일곱 단계 가운데", "Zwei von sieben"), state = SideState.STOPPED),
            noDate.copy(answer = "", state = SideState.FAILED, trouble = SideTrouble(SideWhy.OTHER, said)),
            info = info.copy(tokens = "37.5k"),
            task = ::talkDone,
        )
    }

    fun sideAsked() = side(whyThis, howFar, task = { talkSteps(asks = true) })

    fun sideQuestion() = side(whyThis, howFar, task = ::talkAsking)

    /** The question that came back, for the field. */
    val sideTooLong get() = say("이 기록을 처음부터 끝까지 옮겨 적고 문장마다 이유를 달아 줘.", "Schreib den Verlauf ganz ab und begründe jeden Satz.")

    fun sideRefused() = side(whyThis, refused = sideTooLong, task = ::talkWorking)

    fun sideNobody() = side(info = info.copy(answers = null))

    fun sideAway() = side(whyThis, info = info.copy(tokens = "37.5k"), task = ::talkStepsAway)

    fun sideOld() = side(info = info.copy(isRead = false, supported = false, answers = null))

    fun sideUnread() = side(info = info.copy(isRead = false, answers = null, trouble = SideTrouble(SideWhy.OTHER, "disk I/O error")), task = ::talkDone)

    /** The one that was chosen has no sign-in any more. */
    fun sideChosen() = side(whyThis, info = info.copy(chosen = SideAnswerer(ModelChoice("anthropic", "Claude Haiku 5.5", null), "Claude Haiku 5.5")))

    fun talkAsked(request: Request = approval()): Talk {
        online()
        pc.sessions(SessionEdit.Splice(0u, 0u, sessions))
        pc.tell(PhoneUpdate.Requests(listOf(request)))
        return talk(
            listOf(person("u1", ask)) + steps +
                listOf(
                    reply("a1", answer),
                    end("e1", files = 2),
                    person("u2", say("좋습니다. 시험판으로 올려 주세요.", "Sehr gut. Bitte als Vorabversion veröffentlichen.")),
                    reply("a2", say("노트를 확인했습니다. 시험판으로 게시하려면 허용이 필요합니다.", "Die Notizen sind geprüft. Für die Veröffentlichung brauche ich eine Freigabe.")),
                ),
            state(working = true),
        )
    }

    fun talkAsking(): Talk {
        online()
        pc.sessions(SessionEdit.Splice(0u, 0u, sessions))
        pc.tell(PhoneUpdate.Requests(listOf(question(session = "notes"))))
        return talk(listOf(person("u1", ask)) + steps + listOf(reply("a1", answer)), state(working = true))
    }

    fun talkAway(): Talk {
        online()
        pc.sessions(SessionEdit.Splice(0u, 0u, sessions))
        talk(listOf(person("u1", ask)) + steps + listOf(reply("a1", answer), end("e1")), state(working = false))
        pc.away(attempt = 3)
        fun out(id: String, state: Outgoing.State, text: String) = Outgoing(id, "pc", "notes", null, false, text, NOW, state, name = id)
        return talkNow(
            listOf(
                out("o1", Outgoing.State.Refused, say("날짜는 빼 주세요", "Bitte ohne Datum")),
                out("o2", Outgoing.State.Waiting, say("그리고 기능 목록은 짧게 줄여 주세요.", "Und kürze bitte die Liste der Funktionen.")),
            ),
        ).let { it.copy(computer = it.computer?.copy(lastThere = NOW - 3 * MINUTE)) }
    }

    /** Calls of which there are several things to say, each by itself in the conversation, with the lines as the core writes them. */
    fun talkCalls(): Talk {
        online()
        val worker = CoreAgent("Reviewer", say("설정 화면과 글꼴 목록", "Einstellungen und Schriftliste"), "sub1")
        val calls =
            listOf(
                tool(
                    "c1",
                    "grep",
                    "Searched 1 pattern",
                    "pattern: \"a \u00b7 b\" \u00b7 path: src/settings \u00b7 glob *.rs",
                    outcome = "2 matches in 2 files",
                ),
                tool("c2", "read", "Read 1 file", "docs/handbook.pdf \u00b7 pages 12-18", outcome = "312 lines"),
                tool("c3", "deploy_site", "Called 1 tool", "preview \u00b7 docs", outcome = "Ok"),
                tool("c4", "bash", "Ran 1 command", "npm test", ToolState.WARNED, "Exit 1 \u00b7 12s", "1 failing"),
                tool("c5", "agent", "Spawn Reviewer", "", outcome = "Finished \u00b7 1m 5s", agent = worker),
            )
        val said =
            listOf(
                say("찾아보겠습니다.", "Ich suche danach."),
                say("설명서도 읽습니다.", "Ich lese auch das Handbuch."),
                say("미리보기를 올립니다.", "Ich lade die Vorschau hoch."),
                say("테스트를 돌립니다.", "Ich starte die Tests."),
                say("검토를 맡깁니다.", "Ich lasse es prüfen."),
            )
        val rows = said.zip(calls).flatMapIndexed { at, (words, call) -> listOf(reply("a$at", words), call) }
        val line = RowItem("l1", NOW, RowContent.Line(listOf("Context tidied", "38.4k \u2192 246 tokens")))
        return talk(rows + listOf(line, end("e1", files = 2)), state(working = false))
    }

    fun talkFailed(): Talk {
        online()
        return talk(
            listOf(person("u1", ask, "design.png", "changelog.csv")) + steps.take(2) +
                listOf(
                    tool(
                        "x1",
                        "bash",
                        "Ran 1 command",
                        "npm publish --tag next",
                        ToolState.FAILED,
                        "Denied",
                        verdict = Verdict(false, say("게시는 먼저 묻기", "Veröffentlichen nur nach Rückfrage"), null, null),
                    ),
                    RowItem("c1", NOW, RowContent.Compacted(running = false, failed = false)),
                    RowItem(
                        "n1",
                        NOW,
                        RowContent.Notice(
                            NoticeTone.WARNING,
                            "gpt-x rate-limited — switched to gpt-y.",
                            "route-switched",
                            mapOf("from" to "GPT-6.3 Astra", "to" to "Claude Opus 5.6", "reason" to "rate_limited"),
                        ),
                    ),
                    end(
                        "e1",
                        Ending.FAILED,
                        42_000,
                        failure =
                            Failure(
                                "You reached the provider usage limit.",
                                "Wait for the limit to reset, or choose another account.",
                                "429 usage_limit_reached: resets_in_seconds=7140",
                            ),
                    ),
                    person("u2", say("다시 해 보세요", "Versuch es noch einmal")),
                    tool("x2", "bash", "Ran 1 command", "npm test", ToolState.WARNED, "Exit 1 \u00b7 12s", "1 failing"),
                    end("e2", Ending.STOPPED, 15_000),
                ),
            state(working = false),
        )
    }

    // What a limit or an error has stopped, and how it goes on.

    /** Twenty to seven in the evening of the same day, and ten past two in the night after it. */
    private val evening = NOW + 248 * MINUTE
    private val night = NOW + 698 * MINUTE

    private fun talkStopped(end: RowItem, ways: List<WayOn>, goesOnAt: Long? = null, steps: Steps? = null): Talk {
        online()
        pc.sessions(SessionEdit.Splice(0u, 0u, listOf(sessions[0].copy(working = false, needsApproval = false, goesOnAt = goesOnAt)) + sessions.drop(1)))
        val on = WaysOn(end.id, "attempt:a", ways).takeIf { ways.isNotEmpty() }
        return talk(listOf(person("u1", ask)) + this.steps + end, state(working = false).copy(steps = steps, waysOn = on, goesOnAt = goesOnAt))
    }

    private fun limited(until: Long, details: String? = null) =
        end("e1", Ending.FAILED, 42_000, failure = Failure("You reached the provider usage limit.", null, details, UsedUp("Anthropic OAuth", until)))

    /** All that a limit ever offers at a time. [late]: it starts anew in the night after. */
    fun talkLimit(late: Boolean = false, refused: NoWay? = null): Talk {
        val until = if (late) night else evening
        val talk = talkStopped(limited(until), listOf(WayOn.OtherModel, WayOn.WhenReset(until)))
        return talk.copy(ways = WaysAsked(refused = refused?.let { "attempt:a" to it }))
    }

    /** The limit has started anew, and nobody had said that it shall go on by itself. */
    fun talkLimitOver() = talkStopped(limited(NOW - MINUTE), listOf(WayOn.OtherModel, WayOn.Now))

    /** The person has chosen another model by hand. */
    fun talkLimitLeft() = talkStopped(limited(evening), listOf(WayOn.Now))

    fun talkBroken() = talkStopped(
        end("e1", Ending.FAILED, 42_000, failure = Failure("Provider is temporarily unavailable.", null, "Anthropic OAuth API 500")),
        listOf(WayOn.Again),
    )

    /** The computer goes on by itself, in the evening or [late]. [steps]: its agent has set itself some, and three are left. */
    fun talkWaits(steps: Boolean = false, late: Boolean = false): Talk {
        val until = if (late) night else evening
        val list = steps(*phases(done = 4, dropped = false), pace = StepsPace.STOPPED).takeIf { steps }
        return talkStopped(limited(until), listOf(WayOn.OtherModel), until, list)
    }

    /** One waits for the evening, and one for a day that has a name. */
    fun waits(): Home {
        online()
        val until = mapOf("notes" to evening, "import" to NOW + 3 * 24 * 60 * MINUTE)
        val all = sessions.map { it.copy(working = it.id == "fonts", needsApproval = false, goesOnAt = until[it.id]) }
        pc.sessions(SessionEdit.Splice(0u, 0u, all), more = true)
        return homeNow()
    }

    val models =
        listOf(
            ModelGroup("openai-oauth", "OpenAI OAuth", listOf(ModelName("a", "GPT-6.3 Astra"), ModelName("b", "GPT-6.2 Astra"))),
            ModelGroup(
                "anthropic",
                "Anthropic API",
                listOf("Claude Opus 5.6", "Claude Fable 5.2", "Claude Sonnet 5.6", "Claude Haiku 5.5").map { ModelName(it, it) },
            ),
        )

    /** Tasks that a limit has stopped, for their notifications: one goes on in the evening, one in the night, and one by a press alone. */
    fun stops() = listOf(evening, night, null).map { at ->
        val why = ModelFailure("You reached the provider usage limit.", null, null, ModelUsedUp("Anthropic OAuth", at ?: evening))
        Note.Failed(home, sessions[0].title, null, why, at)
    }

    /** An answer that is mostly code, with words that do not fit on a line. */
    fun talkCode(): Talk {
        online()
        val code =
            """
            ${say("원인은 `clock.now()`를 두 번 부르는 부분입니다.", "Ursache ist der doppelte Aufruf von `clock.now()`.")}

            ```rust
            /// Charges once, however often it is called.
            pub fn charge(&self, order: &Order) -> Result<Receipt, PayError> {
                let now = self.clock.now(); // the only look at the clock
                if order.expires_at < now {
                    return Err(PayError::Expired { at: now });
                }
                self.gateway.capture(order.id, 12_900)
            }
            ```

            ```diff
            @@ -14,3 +14,3 @@
            -    let started = SystemTime::now();
            +    let started = self.clock.now();
                 self.retry(started)
            ```

            > ${say("테스트에서만 시계를 바꿔 끼우고, 제품 코드의 동작은 그대로입니다.", "Nur der Test tauscht die Uhr aus, das Verhalten bleibt gleich.")}

            - [x] ${say("결제 테스트 200회 반복 통과", "Zahlungstest 200-mal bestanden")}
            - [ ] ${say("주문 테스트 확인", "Bestelltests prüfen")}
            """.trimIndent()
        return talk(listOf(person("u1", say("고친 코드를 보여 주세요", "Zeig mir die Änderung")), reply("a1", code), end("e1", ms = 8_000)), state(working = false))
    }

    /** On a tablet the list stands beside. */
    private fun listed() {
        if (computer.sessions.isEmpty()) pc.sessions(SessionEdit.Splice(0u, 0u, sessions))
    }

    fun talkOpening(): Talk {
        online()
        listed()
        cores.follow(home)
        return talkNow()
    }

    private fun ask(request: Request, session: String): Ask {
        online()
        pc.sessions(SessionEdit.Splice(0u, 0u, sessions))
        pc.tell(PhoneUpdate.Requests(listOf(request)))
        return homeNow().waiting.single().also { check(it.request.session.session == session) }
    }

    fun requestCommand() = ask(
        approval().copy(
            kind =
                RequestKind.Tool(
                    "bash",
                    "gh release create v1.4.0-pre.3 \\\n  --prerelease \\\n  --title \"Coy 1.4.0-pre.3\" \\\n  --notes-file out/notes-ko.md \\\n  dist/coy-linux-x64.tar.zst dist/coy-windows-x64.zip dist/SHA256SUMS",
                    Lasting.SESSION,
                    null,
                    null,
                ),
            expiresAt = NOW + 28 * MINUTE,
        ),
        "notes",
    )

    fun requestEdit() = ask(edit(), "fonts")

    fun requestTakeover() = requestAtTheComputer().run { copy(request = request.copy(asks = Asks.AtTheComputer(Handing.Takeover))) }

    fun requestQuestion() = ask(question(), "flaky")

    fun requestQuestions() = ask(questions(), "flaky")

    fun requestAtTheComputer() = ask(
        Request(
            "c1",
            "fonts",
            RequestKind.AtTheCore(CoreOnly.Other("computer")),
            say("설치 창의 단추를 눌러야 합니다.", "Eine Schaltfläche im Installationsfenster muss gedrückt werden."),
            null,
            NOW - MINUTE,
            null,
        ),
        "fonts",
    )

    private val packages =
        FakeCore.command(
            "c1",
            "notes",
            CommandAsks.YES_NO,
            "Do you want to continue? [Y/n]",
            listOf("The following NEW packages will be installed:", "  ripgrep", "After this operation, 4,914 kB of additional disk space will be used."),
            "sudo apt-get install ripgrep",
            NOW - MINUTE,
        )

    fun requestCommandAsks() = ask(packages, "notes")

    fun requestPassword() = ask(
        FakeCore.command(
            "c2",
            "notes",
            CommandAsks.PASSWORD,
            "[sudo] password for mina:",
            listOf("[sudo] password for mina:", "Sorry, try again."),
            "sudo install -m 755 target/release/coy /usr/local/bin/coy",
            NOW - MINUTE,
        ),
        "notes",
    )

    fun requestName() = ask(
        FakeCore.command(
            "c3",
            "notes",
            CommandAsks.TEXT,
            "package name: (demo)",
            listOf("This utility will walk you through creating a package.json file.", "Press ^C at any time to quit."),
            "npm init",
            NOW - MINUTE,
        ),
        "notes",
    )

    /** It was not started where it can ask. */
    fun requestDeaf() = requestCommandAsks().run {
        copy(request = request.copy(asks = (request.asks as Asks.Command).copy(takesAnswer = false, canRunAgain = true)))
    }

    /** The same over the field of its conversation. */
    fun talkCommandAsks() = talkAsked(packages)

    fun homeCommandAsks(): Home {
        online()
        pc.sessions(SessionEdit.Splice(0u, 0u, sessions), more = true)
        pc.tell(PhoneUpdate.Requests(listOf(packages)))
        return homeNow()
    }

    fun requestDecided() = requestCommand().copy(fate = Fate.Going(Decision.Allow))

    /** A task that somebody is about to start. */
    val task =
        say(
            "결제 테스트가 왜 가끔 실패하는지 찾아서 고쳐 주세요. 고친 뒤에는 200번 반복해서 확인해 주세요.",
            "Finde heraus, warum der Zahlungstest manchmal scheitert, und behebe es. Wiederhole ihn danach 200-mal.",
        )

    /** One that has room on a line. */
    val line = say("이 화면의 여백을 맞춰 주세요", "Gleiche die Abstände an")

    val computer get() = cores.computers.value.first()

    companion object {
        private const val MINUTE = 60_000L

        /** All pictures are taken on a Wednesday at 14:32. */
        val NOW: Long = ZonedDateTime.of(2026, 12, 23, 14, 32, 10, 0, ZoneId.systemDefault()).toInstant().toEpochMilli()
        val INFO: CoreInfo = FakeCore.INFO
    }
}
