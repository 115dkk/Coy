package dev.dkk115.coy.words

import android.content.res.Resources
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Content
import dev.dkk115.coy.model.Doing
import dev.dkk115.coy.model.Failure
import dev.dkk115.coy.model.WaitsFor
import dev.dkk115.coy.model.Work

/**
 * What the core says in English, in the words of the desktop: `Edited 2 files, Ran 1 command`. It follows `tool_words.rs` and `notices.rs`
 * of the desktop, whose tables `scripts/phone/strings.mjs` reads. What a file, a command or a program is called stays as it is, and so
 * does what neither knows.
 */
class CoreText(private val resources: Resources) {
    private val language = resources.language
    private val english = language == "en"

    private fun word(id: Int, vararg names: Any) = resources.text(id, *names)

    private fun Word.of(count: Int) = if (counts) resources.counted(id, count) else resources.text(id, count)

    /** What a call did, or does, and to what where the words for the work do not say that. */
    fun header(tool: Content.Tool): List<String> {
        val name = plain(tool.name)
        val label = tool.label
        // The core knows only that it was a tool.
        val unknown = listOf("Calling ", "Called ", "Failed while calling ").any(label::startsWith) && isNoun(label.substringAfterLast(' '), "tool")
        if (unknown) return OF_TOOL[name]?.let { listOf(word(it)) } ?: listOf(word(R.string.core_call_tool), tool.name.removePrefix("functions."))
        if (english) return listOf(label)
        title(name, label)?.let { return it }
        val parts = label.split(", ").map { part(name, it) }
        // A list of names is no list of counted parts.
        return listOf(if (parts.all { it == null }) label else resources.listed(label.split(", ").zip(parts) { said, known -> known ?: said }))
    }

    /** One counted part of a header: `Edited 2 files`. */
    private fun part(tool: String, text: String): String? {
        val digit = text.indexOfFirst { it.isDigit() }.takeIf { it >= 0 } ?: return null
        val verb = text.substring(0, digit).trimEnd().removePrefix("Failed while ")
        val count = text.substring(digit).substringBefore(' ').toIntOrNull() ?: return null
        val noun = text.substring(digit).substringAfter(' ', "")
        fun fits(active: String, done: String, name: String) = (verb.equals(active, ignoreCase = true) || verb == done) && isNoun(noun, name)
        COUNTED.find { fits(it.active, it.done, it.noun) }?.let { work ->
            val one = count == 1 && !(work.koreanCountsOne && language == "ko")
            return (if (one) work.one else work.many).of(count)
        }
        NAMED.find { fits(it.active, it.done, it.noun) }?.let { return times(word(it.name), count) }
        // A command whose result was lost has been started, and one that follows an edit verifies it.
        if (isNoun(noun, "command") && verb in setOf("Started", "Verifying", "Verified")) {
            return COUNTED.first { it.noun == "command" }.many.of(count)
        }
        if (verb == "Using" || verb == "Used") {
            val server = if (noun.endsWith(" tools")) noun.removeSuffix(" tools") else noun.removeSuffix(" tool").takeIf { it != noun }
            if (server != null) return times(if (server == "MCP") word(R.string.core_mcp_tool) else word(R.string.core_mcp_server, server), count)
        }
        return OF_TOOL[tool]?.let { times(word(it), if (isNoun(noun, "tool")) 1 else count) }
    }

    private fun times(label: String, count: Int) = if (count > 1) word(R.string.core_times, label, count) else label

    /** A header that is no count of work. */
    private fun title(tool: String, label: String): List<String>? {
        val whole =
            when {
                tool == "handoff_user" -> R.string.core_hand_off
                label == "Described" -> R.string.core_tool_description
                else -> CONDUCTS[label]
            }
        if (whole != null) return listOf(word(whole))
        val replies = label.removeSuffix(" agent replies").takeIf { it != label }?.toIntOrNull()
        if (replies != null) return listOf(Word(R.plurals.core_agent_replies, counts = true).of(replies))
        listOf("Loading ", "Loaded ", "Failed while loading ").firstOrNull(label::startsWith)?.let { verb ->
            val names = label.removePrefix(verb)
            return listOf(if (names.substringBefore(' ').all(Char::isDigit)) word(R.string.core_tool_loading) else word(R.string.core_loaded, names))
        }
        if (label.startsWith("Described ")) return listOf(word(R.string.core_tool_description), label.removePrefix("Described "))
        if (label.any(Char::isDigit)) return null
        val begun = listOf("Started ", "Queued ").any(label::startsWith) || listOf(" progress", " status").any(label::endsWith)
        val ended = listOf(" output", " results", " response").any(label::endsWith)
        return when {
            begun -> listOf(word(R.string.core_background_task))
            ended -> listOf(word(R.string.core_background_output))
            else -> null
        }
    }

    /** What a call was about, in the core's own words and in full: the facts of its summary. A command is one, with every dot in it. */
    fun about(tool: Content.Tool): List<String> = when {
        tool.summary.isBlank() -> emptyList()

        isShell(plain(tool.name)) || plain(tool.name) in ABOUT_ONE -> listOf(tool.summary)

        // The line over the field tells the steps. What is left to say is what the agent has noted of one.
        plain(tool.name) == "todo" -> factsOf(tool.summary).filter { !it.startsWith("op=") && it !in STEP_ACTS }.map { it.removePrefix("note=") }

        else -> factsOf(tool.summary)
    }

    /** What a call was about, without the words that name an argument. */
    fun summary(tool: Content.Tool): List<String> {
        val name = plain(tool.name)
        val text = tool.summary
        val parts = about(tool)
        if (english || parts.isEmpty() || isShell(name) || name in ABOUT_ONE) return parts
        val counted = if (parts.size == 1) measure(text)?.let(::listOf) else null
        return when (name) {
            "read" -> {
                if (parts.size == 2) window(parts[0], parts[1]) ?: parts else counted ?: parts
            }

            "grep", "glob", "find" -> {
                counted ?: parts.filter { it != "path: ." }.map { part ->
                    listOf("pattern: ", "path: ", "glob ").firstOrNull(part::startsWith)?.let(part::removePrefix) ?: part
                }
            }

            "list", "ls" -> {
                counted ?: parts.take(1)
            }

            else -> {
                if (text == "patch") emptyList() else counted ?: parts
            }
        }
    }

    /** `a.rs`, `lines 10-29` as `a.rs:10-29`; null when the second is no part of a file. */
    private fun window(file: String, lines: String): List<String>? = when {
        lines.startsWith("pages ") -> listOf(file, word(R.string.core_page, lines.removePrefix("pages ")))
        lines.startsWith("lines ") -> listOf("$file:${lines.removePrefix("lines ")}")
        lines.startsWith("from line ") -> listOf("$file:${lines.removePrefix("from line ")}+")
        lines.endsWith(" lines") -> listOf("$file:1-${lines.removeSuffix(" lines")}")
        else -> null
    }

    /** What came of a call, by its facts. A command and another program's tool may print what the core would say: that stays as it is. */
    fun outcome(tool: Content.Tool): List<String> {
        val text = tool.outcome ?: return emptyList()
        val name = plain(tool.name)
        if (name == "handoff_user") HANDED.entries.find { text.startsWith(it.key) }?.let { return listOf(word(it.value)) }
        val printed = isShell(name) || tool.name.startsWith("mcp__")
        val parts = text.split(DOT)
        // What the core tells the agent when the person has said no (`not_approved` in policy/pipeline.rs).
        if (parts.last().run { startsWith("tool \"") && "\" was not approved: denied by user" in this }) return listOf(word(R.string.core_denied))
        val stopped = parts[0] in STATES

        fun worded(place: Int, part: String): String? {
            STATES[part]?.let { return word(it) }
            val known = if (printed && part != "(No Output)") exit(part) ?: time(part) else done(name, part) ?: measure(part)
            return known ?: if (place > 0 && stopped) sentence(part) ?: sentence(part.substringAfter(": ")) else null
        }
        val shown = ArrayList<String>()
        var printing = false
        parts.withIndex().filter { !it.value.startsWith("task_id: ") }.forEach { (place, part) ->
            val words = worded(place, part)
            // Two parts that a program printed are one line of its own, as it wrote it.
            if (printing && words == null) {
                shown[shown.lastIndex] += DOT + part
            } else {
                // In English the core's words are those of the app.
                shown += words.takeIf { !english } ?: part
            }
            printing = printed && words == null
        }
        return shown
    }

    /** `Updated 2 Files`: the header says what was done to them. */
    private fun done(tool: String, text: String): String? {
        val verb = text.substringBefore(' ')
        if (tool != "apply_patch" || verb !in setOf("Updated", "Created", "Deleted", "Checked")) return null
        return text.substringAfter(' ').let { measure(it) ?: it }
    }

    private fun exit(text: String): String? =
        text.removePrefix("Exit ").takeIf { it != text && it.toLongOrNull() != null }?.let { word(R.string.core_exit, it) }

    /** `1h 2m 3s` in the language of the app. */
    private fun time(text: String): String? {
        val seconds =
            text.split(' ').sumOf { part ->
                val unit = mapOf('s' to 1L, 'm' to 60L, 'h' to 3_600L, 'd' to 86_400L)[part.lastOrNull()] ?: return null
                (part.dropLast(1).toLongOrNull() ?: return null) * unit
            }
        return resources.elapsed(seconds * 1_000).ifEmpty { null }
    }

    /** `Exit 2`, `12 lines`, `+3 lines`: a part of an outcome in the core's own words; null for anything else. */
    private fun measure(text: String): String? {
        (exit(text) ?: time(text))?.let { return it }
        when (text) {
            "(No Output)", "No output" -> return word(R.string.core_no_output)
            "No results", "No Results" -> return word(R.string.core_no_results)
            "Ok", "Job done" -> return word(R.string.core_completed)
        }
        if (" in " in text) {
            val matches = measure(text.substringBefore(" in ")) ?: return null
            val files = measure(text.substringAfter(" in ")) ?: return null
            return word(R.string.core_in_files, matches, files)
        }
        if (text.startsWith('+') ||
            text.startsWith('-')
        ) {
            return text.drop(1).takeIf { it.firstOrNull()?.isDigit() == true }?.let { lines -> measure(lines)?.let { text.take(1) + it } }
        }
        val count = text.substringBefore(' ').toIntOrNull() ?: return null
        val noun = text.substringAfter(' ', "").lowercase()
        return RESULTS.entries.find { isNoun(noun, it.key) }?.value?.of(count)
    }

    /** A whole sentence that the desktop has words for. */
    private fun sentence(text: String): String? {
        val bare = text.trim()
        (SENTENCES[bare] ?: SENTENCES["$bare."])?.let { return ended(word(it)) }
        for ((template, id) in TEMPLATES) {
            val value = template.matchEntire(bare)?.groupValues?.get(1) ?: continue
            return if (id == R.string.core_try_again_in_wait) word(R.string.core_provider_wait, time(value) ?: value) else word(id, value)
        }
        return null
    }

    private fun ended(text: String) = if (text.last() in ".!?…。") {
        text
    } else if (language == "ja" || language.startsWith("zh")) {
        "$text。"
    } else {
        "$text."
    }

    /** Why a turn failed, and what the person can do about it. For a limit that is used up the second is [resets], when it starts anew. */
    fun failure(failure: Failure, resets: String? = null): Pair<String, String?> {
        failure.limit?.let { limit ->
            val reached = if (limit.provider == null) word(R.string.limit_reached_any) else word(R.string.limit_reached, limit.provider)
            return reached to resets?.let { word(R.string.limit_resets, it) }
        }
        // When several models failed the core says why of each, with its provider before it: `Cursor Opus: no quota; …`. The two are one name.
        fun said(text: String) = (if (english) null else sentence(text)) ?: text.replace(DOT, " ")
        return said(failure.summary) to failure.recovery?.let(::said)
    }

    /** A line of the core's as a sentence: `Provider overloaded: retry 2/5`. What is behind its first dot may be a name that has one, too. */
    private fun inSentence(line: String) = line.replaceFirst(DOT, ": ")

    fun notice(notice: Content.Notice): String {
        val code = notice.code ?: return inSentence(notice.text)
        val names = notice.names.toMutableMap()
        // The core sets a provider before a model that two of them have. In a sentence they are one name.
        for (name in listOf("from", "to")) names[name]?.let { names[name] = it.replaceFirst(DOT, " ") }
        names.putIfAbsent("limit", notice.names["count"] ?: if (code == "stop-hook-limit-reached") "1" else "4")
        names.putIfAbsent("count", "1")
        names.putIfAbsent("event", "Stop")
        names.putIfAbsent("pointer", "/")
        val reason = names.remove("reason").orEmpty()
        val why = if (code == "route-switched") ROUTE_REASONS[reason] ?: R.string.core_route_unavailable else FAILURE_REASONS[reason]
        if (why != null) names["reason"] = word(why)
        names["plugin"]?.let { names["program"] = "${names["program"]} ($it)" }
        val phrase =
            PHRASES.find { phrase ->
                phrase.code == code &&
                    phrase.given.all { (name, value) -> (notice.names[name] ?: "1".takeIf { name == "count" }) == value } &&
                    phrase.names.all { !names[it].isNullOrEmpty() }
            } ?: return inSentence(notice.text)
        val given: List<Any> = phrase.names.map { name -> names.getValue(name).let { if (name == "count") it.toIntOrNull() ?: 0 else it } }
        val said = word(phrase.text, *given.toTypedArray())
        return if (code == "hook-failed") (listOf(said) + afterAHook(names)).joinToString(" ") else said
    }

    /** What becomes of the call that a failed hook was asked about, and what the hook itself said of it. */
    private fun afterAHook(names: Map<String, String>) = listOfNotNull(
        word(if (names["refused"] == "yes") R.string.core_hook_refuses else R.string.core_hook_passed_over),
        names["said"]?.takeIf { it.isNotEmpty() }?.let { word(R.string.core_hook_said, it) },
    )

    /** What the agent does now, and for how long it has once that is a second. */
    fun doing(doing: Doing, waitsFor: WaitsFor?, now: Long): List<String> =
        listOf(work(doing, waitsFor), resources.elapsed(doing.workedMs(now))).filter { it.isNotEmpty() }

    fun work(doing: Doing?, waitsFor: WaitsFor?): String = word(
        when (waitsFor) {
            WaitsFor.Approval -> {
                R.string.waiting_approval
            }

            WaitsFor.Answer -> {
                R.string.waiting_answer
            }

            null -> {
                when (doing?.what) {
                    Work.Thinking -> R.string.work_thinking
                    Work.StillThinking -> R.string.work_still_thinking
                    Work.Compacting -> R.string.compacting
                    Work.RateLimited -> R.string.work_rate_limited
                    Work.Overloaded -> R.string.work_overloaded
                    Work.ServerError -> R.string.work_server_error
                    Work.SignInRefused -> R.string.work_sign_in
                    Work.SafetyRefused -> R.string.work_safety
                    Work.NoAnswerYet -> R.string.work_no_answer
                    Work.Stalled -> R.string.work_stalled
                    Work.Reconnecting -> R.string.reconnecting
                    Work.LocalSpeed -> R.string.work_local_speed
                    Work.LocalReady -> R.string.work_local_ready
                    Work.LocalAnswer -> R.string.work_local_answer
                    Work.LocalLoad -> R.string.work_local_load
                    Work.Working, null -> R.string.working
                }
            }
        },
    )

    companion object {
        /** Between two facts in a line that the core has written. It is there to be read: what a person sees is not joined with it. */
        private const val DOT = " \u00b7 "

        /** The facts of a line that the core has written. What stands in quotes, as the pattern of a search does, is one of them. */
        internal fun factsOf(line: String): List<String> {
            val facts = ArrayList<String>()
            for (part in line.split(DOT)) {
                // A quote that never ends keeps the rest together as it was written.
                if (facts.isNotEmpty() && facts.last().count { it == '"' } % 2 == 1) facts[facts.lastIndex] += DOT + part else facts += part
            }
            return facts
        }

        /** Tools whose summary is one name or one command, with every dot in it. */
        private val ABOUT_ONE = setOf("task", "agent", "bridge")

        /** What an agent does to its list of steps, by the core's words. */
        private val STEP_ACTS = setOf("set", "init", "advance", "done", "start", "drop", "append", "rm", "view")

        /** The sentences that the core has put a value into. */
        private val TEMPLATES: List<Pair<Regex, Int>> =
            SENTENCES.filterKeys { "{{" in it }.map { (text, id) ->
                Regex(Regex.escape(text.substringBefore("{{")) + "(.+)" + Regex.escape(text.substringAfter("}}"))) to id
            }

        /** A tool's name as the tables have it: `functions.Read` is `read`, `mcp__a__b-c` is `b_c`. */
        internal fun plain(tool: String): String {
            val own = tool.removePrefix("functions.")
            val name = if (own.startsWith("mcp__") && "__" in own.removePrefix("mcp__")) own.removePrefix("mcp__").substringAfter("__") else own
            return name.lowercase().replace('-', '_')
        }

        internal fun isShell(tool: String) = tool in setOf("shell", "bash", "bash_session", "shell_command", "job_wait")

        /** [noun], in its singular or its plural. */
        private fun isNoun(word: String, noun: String) =
            word == noun || word == "${noun}s" || word == "${noun}es" || (noun.endsWith('y') && word == "${noun.dropLast(1)}ies")
    }
}

/** What became of a step that the person was to do, by how the core begins to tell the agent (`takeover_outcome` in handoff.rs). */
private val HANDED: Map<String, Int> =
    mapOf(
        "User pressed Done" to R.string.done,
        "User chose a saved login" to R.string.done,
        "entered" to R.string.done,
        "user_skipped" to R.string.skipped,
        "expired" to R.string.expired,
        "blocked" to R.string.unavailable,
    )

/** What a request for leave is about, by the tool: the desktop's `toolActionNoun` in approval.rs. */
enum class Action(val tools: Set<String>, val noun: Int) {
    Command(setOf("shell", "bash", "powershell", "exec", "run_command"), R.string.run_command),
    Edit(setOf("edit", "write", "multi_edit", "apply_patch", "patch", "notebook_edit"), R.string.edit_files),
    Network(setOf("web_fetch", "web_search", "fetch", "http"), R.string.network_request),
    Phone(setOf("send_to_phone"), R.string.send_to_phone),
    Setup(setOf("setup"), R.string.core_setup),

    /** The person's own Firefox (`OWN_BROWSER` in the core). */
    OwnBrowser(setOf("own_browser"), R.string.own_browser),

    /** What an agent is about to do on a page (`PAGE_SENDS` and its neighbours in requests.rs). */
    PageSend(setOf("browser:send"), R.string.page_send),
    PageUpload(setOf("browser:upload"), R.string.page_upload),
    PagePay(setOf("browser:pay"), R.string.page_pay),
    PageScript(setOf("browser:script"), R.string.page_script),
    PageAnswer(setOf("browser:answer"), R.string.page_answer),
    ;

    companion object {
        fun of(tool: String): Action? = tool.lowercase().let { name -> entries.find { name in it.tools } }
    }
}
