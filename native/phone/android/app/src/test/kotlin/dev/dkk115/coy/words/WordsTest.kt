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
import dev.dkk115.coy.model.Tone
import dev.dkk115.coy.model.ToolState
import dev.dkk115.coy.model.WaitsFor
import dev.dkk115.coy.model.Work
import dev.dkk115.coy.ui.parts.SECRET_QUESTION
import dev.dkk115.coy.ui.parts.why
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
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
    private fun words(language: String): Resources {
        RuntimeEnvironment.setQualifiers(language)
        return RuntimeEnvironment.getApplication().resources
    }

    private fun tool(name: String, label: String = "", summary: String = "", outcome: String? = null) =
        Content.Tool(name, label, summary, false, ToolState.Done, outcome, null, null)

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
                tool("apply_patch", "Edited 2 files, Ran 1 command") to "파일 2개 편집, 커맨드 1회 실행",
                tool("bash", "Failed while running 1 command") to "커맨드 1회 실행",
                tool("mcp__playwright__browser_click", "Used 2 Playwright tools") to "MCP Playwright 2회",
                tool("frobnicate", "Called 1 tool") to "도구 호출 \u00b7 frobnicate",
                tool("goal", "Called 1 tool") to "목표",
                tool("bash", "A label nobody knows") to "A label nobody knows",
            )
        for ((tool, meant) in cases) assertEquals(meant, ko.header(tool))
        assertEquals("Read 3 files", CoreText(words("en-rUS")).header(tool("read", "Read 3 files")))
        assertEquals(
            "the parts are joined as the language joins them",
            true,
            "、" in CoreText(words("ja-rJP")).header(tool("read", "Read 3 files, Ran 1 command")),
        )
    }

    @Test
    fun `outcomes and summaries lose the core's English and keep what a program said`() {
        val ko = CoreText(words("ko-rKR"))
        assertEquals("종료 0 \u00b7 1분 05초", ko.outcome(tool("shell", outcome = "Exit 0 \u00b7 1m 5s")))
        assertEquals("실패 \u00b7 Done \u00b7 no", ko.outcome(tool("shell", outcome = "Failed \u00b7 Done \u00b7 no")))
        assertEquals("a.rs \u00b7 +3줄 \u00b7 -1줄", ko.outcome(tool("apply_patch", outcome = "Updated a.rs \u00b7 +3 lines \u00b7 -1 line")))
        assertEquals("Done", ko.outcome(tool("shell", outcome = "Done")))
        assertEquals("a.rs:10-29", ko.summary(tool("read", summary = "a.rs \u00b7 lines 10-29")))
        assertEquals("needle \u00b7 src", ko.summary(tool("grep", summary = "pattern: needle \u00b7 path: src")))
        assertEquals("ls -la \u00b7 lines 3", ko.summary(tool("bash", summary = "ls -la \u00b7 lines 3")))
    }

    @Test
    fun `a failure says what happened and what to do, whatever the core has filled in`() {
        val ko = CoreText(words("ko-rKR"))
        fun said(summary: String, recovery: String?) = ko.failure(Failure(summary, recovery, null))
        assertEquals("프로바이더 사용 한도에 도달했습니다.", said("You reached the provider usage limit.", null).first)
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
        assertEquals(listOf("7일\u00a0\u00b7 Fable", "MONTH"), listOf(week, month).map(ko::limitName))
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
        assertEquals("거의 다 쓴 한도: 7일\u00a0\u00b7 Fable (7% 남음)", ko.warningWords(plan, now))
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
    fun `what the agent does, and that it waits for the person`() {
        val en = CoreText(words("en-rUS"))
        val doing = Doing(Work.Working, since = 1_000)
        assertEquals("Working \u00b7 1m 05s", en.doing(doing, null, 66_000))
        assertEquals(
            "the time it waits is none that it worked",
            "Waiting for approval \u00b7 9s",
            en.doing(doing.copy(waitingSince = 10_000), WaitsFor.Approval, 66_000),
        )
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
