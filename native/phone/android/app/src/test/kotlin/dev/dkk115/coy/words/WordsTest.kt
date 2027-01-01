package dev.dkk115.coy.words

import android.content.res.Resources
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Asks
import dev.dkk115.coy.model.Content
import dev.dkk115.coy.model.Doing
import dev.dkk115.coy.model.Failure
import dev.dkk115.coy.model.Plan
import dev.dkk115.coy.model.PlanAmount
import dev.dkk115.coy.model.PlanLimit
import dev.dkk115.coy.model.Request
import dev.dkk115.coy.model.RequestRef
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.SideTrouble
import dev.dkk115.coy.model.SideWhy
import dev.dkk115.coy.model.Tone
import dev.dkk115.coy.model.ToolState
import dev.dkk115.coy.model.UsedUp
import dev.dkk115.coy.model.WaitsFor
import dev.dkk115.coy.model.Work
import dev.dkk115.coy.ui.parts.DELETION_QUESTION
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.OWN_SITE_QUESTION
import dev.dkk115.coy.ui.parts.OWN_TAB_QUESTION
import dev.dkk115.coy.ui.parts.SECRET_QUESTION
import dev.dkk115.coy.ui.parts.icon
import dev.dkk115.coy.ui.parts.why
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.io.File
import java.time.ZoneOffset
import java.time.ZonedDateTime

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], application = android.app.Application::class)
class WordsTest {
    /** Another test may have been here with an app that has asked a phone of its own. */
    @Before
    fun nobodyHasAskedThePhone() {
        in24Hours = { null }
    }

    private fun words(language: String): Resources {
        RuntimeEnvironment.setQualifiers(language)
        return RuntimeEnvironment.getApplication().resources
    }

    private fun tool(name: String, label: String = "", summary: String = "", outcome: String? = null) =
        Content.Tool(name, label, summary, false, ToolState.Done, outcome, null, null)

    /** The facts of a line, as they stand apart on the screen. */
    private fun List<String>.apart() = joinToString(" | ")

    @Test
    fun `the particle fits the name before it`() {
        val cases =
            mapOf(
                "연필을(를) 놓다" to "연필을 놓다",
                "사과을(를) 놓다" to "사과를 놓다",
                "회사 PC와(과) 연결" to "회사 PC와 연결",
                "노트북와(과) 연결" to "노트북과 연결",
                "서울(으)로" to "서울로",
                "부산(으)로" to "부산으로",
                "버전 6(으)로" to "버전 6으로",
                "버전 7(으)로" to "버전 7로",
                "Sol은(는) 쉽니다" to "Sol은 쉽니다",
                "Testing이(가) 끝남" to "Testing이 끝남",
                "Mixy을(를) 부름" to "Mixy를 부름",
                "\"책\"이(가) 있다" to "\"책\"이 있다",
                "없음" to "없음",
            )
        for ((text, meant) in cases) assertEquals(meant, fitParticles(text))
        assertEquals("Opus로 전환", words("ko-rKR").text(R.string.switched_to, "Opus"))
        assertEquals("모델 3으로 전환", words("ko-rKR").text(R.string.switched_to, "모델 3"))
    }

    @Test
    fun `the headers of tools are the desktop's`() {
        val ko = CoreText(words("ko-rKR"))
        val cases =
            mapOf(
                tool("read", "Read 3 files") to "파일 3개 읽기",
                tool("read", "Read 1 file") to "파일 1개 읽기",
                tool("apply_patch", "Edited 2 files, Ran 1 command") to "파일 2개 편집, 명령어 1회 실행",
                tool("bash", "Failed while running 1 command") to "명령어 1회 실행",
                tool("mcp__playwright__browser_click", "Used 2 Playwright tools") to "MCP Playwright 2회",
                tool("frobnicate", "Called 1 tool") to "도구 호출 | frobnicate",
                tool("goal", "Called 1 tool") to "목표",
                tool("agent", "Stop agent") to "에이전트 중단",
                tool("agent", "3 agent replies") to "에이전트 응답 3개",
                tool("task", "Check result") to "결과 확인",
                tool("task", "Stopped 2 background tasks") to "백그라운드 작업 중단 2회",
                tool("bash", "A label nobody knows") to "A label nobody knows",
            )
        for ((tool, meant) in cases) assertEquals(meant, ko.header(tool).apart())
        assertEquals("Read 3 files", CoreText(words("en-rUS")).header(tool("read", "Read 3 files")).apart())
        assertEquals(
            "the parts are joined as the language joins them",
            true,
            "、" in CoreText(words("ja-rJP")).header(tool("read", "Read 3 files, Ran 1 command")).apart(),
        )
    }

    @Test
    fun `outcomes and summaries lose the core's English and keep what a program said`() {
        val ko = CoreText(words("ko-rKR"))
        assertEquals("종료 0 | 1분 05초", ko.outcome(tool("shell", outcome = "Exit 0 \u00b7 1m 5s")).apart())
        assertEquals("a program's own line", "실패 | Done \u00b7 no", ko.outcome(tool("shell", outcome = "Failed \u00b7 Done \u00b7 no")).apart())
        assertEquals("a.rs | +3줄 | -1줄", ko.outcome(tool("apply_patch", outcome = "Updated a.rs \u00b7 +3 lines \u00b7 -1 line")).apart())
        assertEquals("Done", ko.outcome(tool("shell", outcome = "Done")).apart())
        assertEquals("완료", ko.outcome(tool("handoff_user", outcome = "User pressed Done; page now at https://a.test/")).apart())
        assertEquals("건너뜀", ko.outcome(tool("handoff_user", outcome = "user_skipped")).apart())
        val denied = "Failed \u00b7 tool \"browser\" was not approved: denied by user. Do not retry it"
        assertEquals("거절됨", ko.outcome(tool("browser", outcome = denied)).apart())
        assertEquals("a.rs:10-29", ko.summary(tool("read", summary = "a.rs \u00b7 lines 10-29")).apart())
        assertEquals("needle | src", ko.summary(tool("grep", summary = "pattern: needle \u00b7 path: src")).apart())
        assertEquals("ls -la \u00b7 lines 3", ko.summary(tool("bash", summary = "ls -la \u00b7 lines 3")).apart())
        assertEquals("npm test \u00b7 3 files", ko.summary(tool("task", summary = "npm test \u00b7 3 files")).apart())
    }

    @Test
    fun `the core's dots go in English too, and those of a name stay`() {
        val en = CoreText(words("en-rUS"))
        assertEquals("Call tool | deploy_site", en.header(tool("functions.deploy_site", "Called 1 tool")).apart())
        assertEquals("a.rs | lines 10-29", en.summary(tool("read", summary = "a.rs \u00b7 lines 10-29")).apart())
        assertEquals("echo a \u00b7 b", en.summary(tool("shell", summary = "echo a \u00b7 b")).apart())
        assertEquals("Exit 0 | 1m 5s", en.outcome(tool("shell", outcome = "Exit 0 \u00b7 1m 5s")).apart())
        assertEquals("Failed | Done \u00b7 no", en.outcome(tool("shell", outcome = "Failed \u00b7 Done \u00b7 no")).apart())
        assertEquals("Running | 3s", en.outcome(tool("shell", outcome = "Running \u00b7 task_id: task-1 \u00b7 3s")).apart())
        // A test has one phone at a time.
        val ko = CoreText(words("ko-rKR"))
        assertEquals("a.pdf | 1-3페이지", ko.summary(tool("read", summary = "a.pdf \u00b7 pages 1-3")).apart())
        // A pattern has whatever is looked for in it.
        val looked = tool("grep", summary = "pattern: \"a \u00b7 b\" \u00b7 path: src")
        assertEquals("\"a \u00b7 b\" | src", ko.summary(looked).apart())
        assertEquals("in full, in the core's own words", "pattern: \"a \u00b7 b\" | path: src", ko.about(looked).apart())
        assertEquals(emptyList<String>(), ko.outcome(tool("shell")) + ko.summary(tool("shell")))
    }

    @Test
    fun `an agent's work on its steps leaves the note alone`() {
        val en = CoreText(words("en-rUS"))
        assertEquals(emptyList<String>(), en.about(tool("todo", summary = "op=done")))
        assertEquals(emptyList<String>(), en.summary(tool("todo", summary = "op=start \u00b7 advance")))
        assertEquals("46 commits", en.summary(tool("todo", summary = "done \u00b7 note=46 commits")).apart())
        assertEquals("of no other tool", "op=done", en.summary(tool("deploy", summary = "op=done")).apart())
    }

    @Test
    fun `a sentence of the core's has no dot either`() {
        val en = CoreText(words("en-rUS"))
        fun said(text: String) = en.notice(Content.Notice(Tone.Info, text, null, emptyMap()))
        assertEquals("Provider overloaded: retry 2/5 in 15s", said("Provider overloaded \u00b7 retry 2/5 in 15s"))
        assertEquals("a person named it so", "Schedule: Morning check \u00b7 2", said("Schedule \u00b7 Morning check \u00b7 2"))
        val each = "Anthropic OAuth \u00b7 Opus: quota A; Cursor OAuth \u00b7 Opus: quota B"
        assertEquals("Anthropic OAuth Opus: quota A; Cursor OAuth Opus: quota B" to null, en.failure(Failure(each, null, null)))
        val names = mapOf("from" to "Cursor \u00b7 Opus", "to" to "Antigravity \u00b7 Opus 5", "reason" to "auth")
        val switched = en.notice(Content.Notice(Tone.Warning, "x", "route-switched", names))
        assertTrue(switched, "Cursor Opus" in switched && "Antigravity Opus 5" in switched)
    }

    @Test
    fun `where there is one text for several facts, the language says how they are listed`() {
        val facts = listOf("a", "b", "c")
        for (phone in listOf("en-rUS", "ko-rKR", "de-rDE")) assertEquals(phone, "a, b, c", words(phone).listed(facts))
        for (phone in listOf("ja-rJP", "zh-rCN", "zh-rTW")) assertEquals(phone, "a\u3001b\u3001c", words(phone).listed(facts))
    }

    @Test
    fun `a failure says what happened and what to do, whatever the core has filled in`() {
        val ko = CoreText(words("ko-rKR"))
        fun said(summary: String, recovery: String?) = ko.failure(Failure(summary, recovery, null))
        assertEquals("프로바이더 사용 한도에 도달했습니다.", said("You reached the provider usage limit.", null).first)
        val spent = Failure("You reached the provider usage limit.", null, null, UsedUp("Claude", 5))
        assertEquals("Claude 사용 한도에 도달했습니다." to "내일 오전 2:10에 초기화됩니다.", ko.failure(spent, "내일 오전 2:10"))
        assertEquals("프로바이더 사용 한도에 도달했습니다." to null, ko.failure(spent.copy(limit = UsedUp(null, null))))
        assertEquals("프로바이더 연결이 끊어졌습니다.", said("Connection to the provider was lost.", null).first)
        val (what, how) = said("The provider is temporarily limiting requests.", "Try again in 5m.")
        assertFalse(what.any { it in 'a'..'z' })
        assertEquals(true, how?.contains("5분"))
        assertEquals("the core's own words stay", "agent spawn: no such agent", said("agent spawn: no such agent", null).first)
    }

    @Test
    fun `a notice with a code is worded here`() {
        val ko = CoreText(words("ko-rKR"))
        val notice =
            Content.Notice(
                Tone.Warning,
                "x rate-limited — switched to y.",
                "route-switched",
                mapOf(
                    "from" to "Astra",
                    "to" to "Opus",
                    "reason" to "rate_limited",
                ),
            )
        assertNotEquals(notice.text, ko.notice(notice))
        assertEquals(true, ko.notice(notice).contains("Opus로"))
        assertEquals("one without a name that the phrase needs", notice.text, ko.notice(notice.copy(names = emptyMap())))
        assertEquals("text", ko.notice(Content.Notice(Tone.Info, "text", "nobody-knows", emptyMap())))
    }

    @Test
    fun `a hook that failed is told with what follows and what it said`() {
        fun said(phone: String, vararg more: Pair<String, String>): String {
            val names = mapOf("event" to "PreToolUse", "program" to "guard", "why" to "ended", "number" to "3", "refused" to "no") + more
            return CoreText(words(phone)).notice(Content.Notice(Tone.Warning, "in English", "hook-failed", names))
        }
        assertEquals("The PreToolUse hook guard ended with the exit code 3. Coy went on without it.", said("en-rUS"))
        assertEquals(
            "The PreToolUse hook guard (secrets) ended with the exit code 3. What it was asked about is refused until it works. The hook said: no rules",
            said("en-rUS", "plugin" to "secrets", "refused" to "yes", "said" to "no rules"),
        )
        val ko = said("ko-rKR", "said" to "no rules")
        assertTrue(ko, ko.startsWith("PreToolUse 훅 guard: ") && ko.endsWith(": no rules"))
    }

    @Test
    fun `a size has a space before its unit in every language`() {
        val sizes = listOf(0L, 35L, 999L, 33_600L, 999_500L, 340_200_000L, 1_240_000_000L)
        assertEquals("0 B, 35 B, 999 B, 34 KB, 1 MB, 340 MB, 1.2 GB", sizes.joinToString { words("en-rUS").bytes(it) }.replace('\u00a0', ' '))
        for (phone in listOf("ko-rKR", "de-rDE", "es-rES", "fr-rFR", "it-rIT", "ja-rJP", "pt-rBR", "ru-rRU", "vi-rVN", "zh-rCN", "zh-rTW")) {
            for (size in sizes) assertTrue("$phone: ${words(phone).bytes(size)}", Regex("[0-9.,]+\u00a0\\p{L}{1,2}").matches(words(phone).bytes(size)))
        }
        assertEquals(
            listOf("35\u00a0B", "1,2\u00a0GB", "35\u00a0o", "1,2\u00a0ГБ"),
            listOf("ko-rKR" to 1, "de-rDE" to 6, "fr-rFR" to 1, "ru-rRU" to 6).map {
                words(it.first).bytes(sizes[it.second])
            },
        )
    }

    @Test
    fun `what the core asks about secrets is asked in the person's language`() {
        val source = File("../../../core/crates/mixdog-tools/src/orch/send_to_phone.rs").readText()
        assertTrue("the core asks it in these words", "pub const SECRET_QUESTION: &str = \"$SECRET_QUESTION\";" in source)
        fun why(phone: String, reason: String?) =
            words(phone).why(Request(RequestRef("pc", "r"), SessionRef("pc", "s"), Asks.Leave("send_to_phone", "/w/.env", null), reason, null, 0, null))
        assertEquals(SECRET_QUESTION, why("en-rUS", SECRET_QUESTION))
        for (phone in listOf("ko-rKR", "de-rDE", "zh-rCN")) assertNotEquals(phone, SECRET_QUESTION, why(phone, SECRET_QUESTION))
        assertEquals("an agent's own words stay", listOf("It is needed.", null), listOf("It is needed.", null).map { why("ko-rKR", it) })
    }

    @Test
    fun `the person's own browser is asked about in their language`() {
        // A text as long as these may stand in the line after its name.
        val source = File("../../../core/crates/mixdog-tools/src/desktop/own_browser.rs").readText().replace(Regex("\\s+"), " ")
        val said = mapOf("OWN_SITE_QUESTION" to OWN_SITE_QUESTION, "OWN_TAB_QUESTION" to OWN_TAB_QUESTION)
        for ((name, words) in said) assertTrue("the core says $name in these words", "pub const $name: &str = \"$words\";" in source)
        val asks = Asks.Leave("own_browser", "https://a.test\nInbox", null)
        assertEquals(Action.OwnBrowser to Icons.Globe, Action.of(asks.tool) to asks.icon)
        fun why(phone: String, reason: String) = words(phone).why(Request(RequestRef("pc", "r"), SessionRef("pc", "s"), asks, reason, null, 0, null))
        val others = listOf("ko-rKR", "ja-rJP", "zh-rCN", "zh-rTW", "de-rDE", "es-rES", "fr-rFR", "it-rIT", "pt-rBR", "ru-rRU", "vi-rVN")
        for (question in listOf(OWN_SITE_QUESTION, OWN_TAB_QUESTION)) {
            assertEquals(question, why("en-rUS", question))
            for (phone in others) assertNotEquals(phone, question, why(phone, question))
        }
        assertEquals("Use your own browser", words("en-rUS").text(Action.OwnBrowser.noun))
        for (phone in others) assertNotEquals(phone, "Use your own browser", words(phone).text(Action.OwnBrowser.noun))
        assertEquals("평소 쓰는 브라우저 사용", words("ko-rKR").text(Action.OwnBrowser.noun))
    }

    @Test
    fun `what is said of a page is said in the person's language`() {
        val source = File("../../crates/coy-phone-core/src/requests.rs").readText()
        val said = Regex("const PAGE_\\w+: &str = \"([A-Z].*)\";").findAll(source).map { it.groupValues[1] }.toList()
        assertEquals(4, said.size)
        fun why(phone: String, reason: String) =
            words(phone).why(Request(RequestRef("pc", "r"), SessionRef("pc", "s"), Asks.Leave("browser:send", "", null), reason, null, 0, null))
        for (words in said) {
            assertEquals(words, why("en-rUS", words))
            for (phone in listOf("ko-rKR", "de-rDE", "zh-rCN")) assertNotEquals(phone, words, why(phone, words))
        }
    }

    @Test
    fun `what the core asks before sessions are deleted is asked in the person's language`() {
        val source = File("../../../core/crates/mixdog-core-agents/src/setup/mod.rs").readText().replace(Regex("\\\\\n\\s*"), "")
        assertTrue("the core asks it in these words", DELETION_QUESTION.replace("{{days}}", "{days}") in source)
        val asked = DELETION_QUESTION.replace("{{days}}", "30")
        fun why(phone: String) = words(phone).why(Request(RequestRef("pc", "r"), SessionRef("pc", "s"), Asks.Leave("setup", "", null), asked, null, 0, null))
        assertEquals(asked, why("en-rUS"))
        assertTrue(why("ko-rKR").orEmpty(), why("ko-rKR").orEmpty().startsWith("보관한 지 30일이 지난 세션은 영구 삭제됩니다."))
        for (phone in listOf("de-rDE", "zh-rCN")) assertNotEquals(phone, asked, why(phone))
    }

    @Test
    fun `why a file was kept back has words for every code that the core has`() {
        val en = words("en-rUS")
        val tool = File("../../../core/crates/mixdog-tools/src/orch/send_to_phone.rs").readText()
        val codes = Regex("NotSent::new\\(\\s*\"(\\w+)\"").findAll(tool).mapTo(HashSet()) { it.groupValues[1] } + listOf("tooMany", "noSuchPhone", "storage")
        assertTrue("$codes", codes.containsAll(listOf("noSuchFile", "folder", "refused", "declined", "nobodyToAsk", "stopped")))
        // The core cannot look at its files when it ends, which is over by the time that somebody reads it.
        for (code in codes - "stopping") assertNotEquals(code, en.keptWords("another"), en.keptWords(code))
    }

    @Test
    fun `what is left at a provider is said as the desktop says it`() {
        val ko = words("ko-rKR")
        val now = 1_000_000_000_000L
        val hour = 3_600_000L
        val week = PlanLimit(168 * hour, "", listOf("Fable"), 7, nearlyUsedUp = true, resetsAt = now + 76 * hour)
        val month = PlanLimit(null, "MONTH", emptyList(), 100, resetsAt = now)
        assertEquals(listOf("7일 | Fable", "MONTH"), listOf(week, month).map { ko.limitName(it).apart() })
        val said = listOf(ko.leftWords(week), ko.resetWords(week, now), ko.resetWords(month, now))
        assertEquals(listOf("7% 남음", "3일 4시간 뒤 초기화", "초기화 예정"), said)
        val amounts = listOf(PlanAmount.Kind.Credits to "\$12.50", PlanAmount.Kind.Credits to null, PlanAmount.Kind.Balance to "\$8.42")
        assertEquals(
            listOf("크레딧: \$12.50 남음", "크레딧: 무제한", "잔액: \$8.42"),
            amounts.map { (kind, left) ->
                PlanAmount(kind, left).let { "${ko.amountName(it)}: ${ko.amountWords(it)}" }
            },
        )
        val plan = Plan(listOf(week), emptyList(), at = now - 47 * 60_000L)
        assertEquals(listOf("47분 전 업데이트됨", null), listOf(ko.ageWords(plan, now), ko.ageWords(plan.copy(at = now - 60_000L), now)))
        assertEquals("거의 다 쓴 한도: 7일 Fable (7% 남음)", ko.warningWords(plan, now))
        assertNull(ko.warningWords(null, now))
    }

    @Test
    fun `times are short, and a day is told once it matters`() {
        val now = ZonedDateTime.of(2026, 12, 23, 14, 30, 0, 0, ZoneOffset.UTC).toInstant().toEpochMilli()
        val ko = words("ko-rKR")
        val minute = 60_000L
        fun ago(minutes: Long) = ko.ago(now - minutes * minute, now, ZoneOffset.UTC)
        assertEquals("방금", ago(0))
        assertEquals("3분\u00a0전", ago(3))
        assertEquals("5시간\u00a0전", ago(5 * 60 + 10))
        assertEquals("오전\u00a07:30", ago(7 * 60))
        assertEquals("어제", ago(20 * 60))
        assertEquals("12월 18일", ago(5 * 24 * 60))
        assertEquals("2025년 12월 18일", ko.moment(ZonedDateTime.of(2025, 12, 18, 1, 0, 0, 0, ZoneOffset.UTC).toInstant().toEpochMilli(), now, ZoneOffset.UTC))
        assertEquals("1분 05초", ko.elapsed(65_000))
        assertEquals("3일 4시간", ko.elapsed(76 * 3_600_000L))
        assertEquals("a number stays with its unit", "2\u00a0Min. 14\u00a0s", words("de-rDE").elapsed(134_000))
        assertEquals("", ko.elapsed(400))
        assertEquals("4\u00a0min\u00a0ago", words("en-rUS").ago(now - 4 * minute, now, ZoneOffset.UTC))
        assertEquals(
            "a language that the app does not have gets English words with English times",
            "Yesterday",
            words("fi-rFI").ago(now - 20 * 60 * minute, now, ZoneOffset.UTC),
        )
    }

    @Test
    fun `when it goes on is said with its day, unless that is today`() {
        // A Friday, half past two in the afternoon, as the desktop's own cases have it (goes_on.rs).
        val now = ZonedDateTime.of(2026, 12, 25, 14, 30, 0, 0, ZoneOffset.UTC).toInstant().toEpochMilli()
        val minute = 60_000L
        val (evening, night, monday, year) = listOf(250L, 700L, 3_630L, 12_270L).map { now + it * minute }

        fun Resources.both(at: Long, stays: Boolean = false) =
            (dayAndTime(at, now, stays, ZoneOffset.UTC) to goesOn(at, now, stays, ZoneOffset.UTC)).toList().map { it.replace('\u00a0', ' ') }
        val en = words("en-rUS")
        assertEquals(listOf("6:40 PM", "Continues at 6:40 PM"), en.both(evening))
        assertEquals(listOf("Tomorrow 2:10 AM", "Continues tomorrow at 2:10 AM"), en.both(night))
        assertEquals(listOf("Monday 3:00 AM", "Continues Monday at 3:00 AM"), en.both(monday))
        assertEquals(listOf("Jan 3, 2027 3:00 AM", "Continues Jan 3, 2027 at 3:00 AM"), en.both(year))
        assertEquals("who reads it tomorrow", listOf("Saturday 2:10 AM", "Continues Saturday at 2:10 AM"), en.both(night, stays = true))
        assertEquals("18:40", words("de-rDE").both(evening)[0])
        in24Hours = { false }
        assertEquals("as the person has set the phone", "6:40 PM", words("de-rDE").both(evening)[0])
        in24Hours = { true }
        assertEquals(listOf("18:40", "Continues at 18:40"), words("en-rUS").both(evening))
        in24Hours = { null }
        val ko = words("ko-rKR")
        assertEquals(listOf("오후 6:40", "오후 6:40에 계속 예정"), ko.both(evening))
        assertEquals(listOf("내일 오전 2:10", "내일 오전 2:10에 계속 예정"), ko.both(night))
        assertEquals(listOf("월요일 오전 3:00", "월요일 오전 3:00에 계속 예정"), ko.both(monday))
    }

    @Test
    fun `what the agent does, and that it waits for the person`() {
        val en = CoreText(words("en-rUS"))
        val doing = Doing(Work.Working, since = 1_000)
        assertEquals("Working | 1m 05s", en.doing(doing, null, 66_000).apart())
        assertEquals(
            "a local model is measured",
            "Waiting for the speed optimization of a local model… | 1m 05s",
            en.doing(doing.copy(what = Work.LocalSpeed), null, 66_000).apart(),
        )
        assertEquals(
            "the time it waits is none that it worked",
            "Waiting for approval | 9s",
            en.doing(doing.copy(waitingSince = 10_000), WaitsFor.Approval, 66_000).apart(),
        )
    }

    @Test
    fun `the side chat has a sentence for all that can go wrong, and none speaks of a session`() {
        for (phone in listOf("en-rUS", "ko-rKR", "de-rDE")) {
            val words = words(phone)
            for (why in SideWhy.entries) {
                for (asked in SideAsked.entries) {
                    val said = words.sideSaid(SideTrouble(why, "x".repeat(900)), asked)
                    assertFalse(
                        "$phone $why: ${said.what}",
                        said.what.isEmpty() || Regex("session|세션|Sitzung", RegexOption.IGNORE_CASE).containsMatchIn(said.what),
                    )
                    assertEquals("a provider may say very much", 600, said.detail?.length)
                }
            }
        }
        val ko = words("ko-rKR")
        assertEquals("연결이 끊겼습니다. 질문을 다시 보내세요.", ko.sideSaid(SideTrouble(SideWhy.Unreachable), SideAsked.Question).what)
        assertEquals("연결 안 됨", ko.sideSaid(SideTrouble(SideWhy.Unreachable), SideAsked.Change).what)
    }

    @Test
    fun `every reader of Chinese and of Portuguese gets their own`() {
        val own =
            mapOf(
                "zh-rCN" to "zh-Hans",
                "zh-rSG" to "zh-Hans",
                "zh-rTW" to "zh-Hant",
                "zh-rHK" to "zh-Hant",
                "pt-rBR" to "pt-BR",
                "pt-rPT" to "pt-BR",
                "fi-rFI" to "en",
            )
        for ((phone, words) in own) assertEquals(phone, words, words(phone).language)
    }
}
