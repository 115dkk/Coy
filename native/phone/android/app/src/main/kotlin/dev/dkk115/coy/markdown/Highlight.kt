package dev.dkk115.coy.markdown

/** What a part of a program is, as far as it can be told without knowing the language in full. */
enum class Ink { Comment, Keyword, String, Number, Type, Function, Meta, Added, Removed }

data class Inked(val from: Int, val to: Int, val ink: Ink)

/**
 * Colours for the code in a reply. It knows the comments, the strings and the words of the languages that agents write most, and reads the
 * rest alike: a phone shows a few lines at a time, and a grammar for each language would weigh more than the app.
 */
object Highlight {
    private class Language(
        words: String,
        val line: List<String> = listOf("//"),
        val open: String? = "/*",
        val close: String? = "*/",
        val quotes: String = "\"'",
        val triple: Boolean = false,
        val ignoresCase: Boolean = false,
    ) {
        val words = words.split(' ').toHashSet()
    }

    private const val C_LIKE =
        "auto bool break case catch char class const constexpr continue default delete do double else enum extern false float for goto if " +
            "inline int long namespace new nullptr operator override private protected public return short signed sizeof static struct " +
            "switch template this throw true try typedef typename union unsigned using virtual void volatile while"

    private val rust =
        Language(
            "as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return " +
                "self Self static struct super trait true type unsafe use where while",
            quotes = "\"",
        )
    private val script =
        Language(
            "abstract any as async await boolean break case catch class const continue debugger declare default delete do else enum export " +
                "extends false finally for from function get if implements import in instanceof interface keyof let new null number of private " +
                "protected public readonly return satisfies set static string super switch this throw true try type typeof undefined unknown var " +
                "void while yield",
            quotes = "\"'`",
        )
    private val python =
        Language(
            "and as assert async await break case class continue def del elif else except False finally for from global if import in is lambda " +
                "match None nonlocal not or pass raise return self True try while with yield",
            line = listOf("#"),
            open = null,
            close = null,
            triple = true,
        )
    private val kotlin =
        Language(
            "abstract actual annotation as break by catch class companion const constructor continue data do else enum expect false final " +
                "finally for fun get if import in init inline interface internal is it lateinit null object open operator override package " +
                "private protected public return sealed set super suspend this throw true try typealias val var vararg when while",
            triple = true,
        )
    private val java =
        Language(
            "abstract assert boolean break byte case catch char class const continue default do double else enum extends false final finally " +
                "float for if implements import instanceof int interface long native new null package private protected public record return " +
                "sealed short static super switch synchronized this throw throws true try var void volatile while yield",
            triple = true,
        )
    private val csharp =
        Language(
            "$C_LIKE abstract async await base byte decimal event foreach get in interface internal is lock null object out params partial readonly record ref sealed set string var where",
        )
    private val go =
        Language(
            "any bool break byte case chan const continue default defer else error fallthrough false float64 for func go goto if import int " +
                "interface map nil package range return rune select string struct switch true type uint var",
            quotes = "\"'`",
        )
    private val swift =
        Language(
            "as async await break case catch class continue default defer do else enum extension false for func guard if import in init " +
                "inout internal is let nil open private protocol public return self Self static struct super switch throw throws true try var " +
                "where while",
            quotes = "\"",
            triple = true,
        )
    private val shell =
        Language(
            "alias case cd do done echo elif else esac eval exec exit export false fi for function if in local printf read return set shift " +
                "source sudo then true unset until while",
            line = listOf("#"),
            open = null,
            close = null,
        )
    private val powershell =
        Language(
            "begin break catch class continue do else elseif end exit filter finally for foreach function if in param process return switch " +
                "throw trap try until while",
            line = listOf("#"),
            open = "<#",
            close = "#>",
            ignoresCase = true,
        )
    private val sql =
        Language(
            "add all alter and as asc between by case check column constraint create cross default delete desc distinct drop else end exists " +
                "false foreign from full group having if in index inner insert into is join key left like limit not null offset on or order " +
                "outer primary references returning right select set table then true union unique update using values view when where with",
            line = listOf("--"),
            quotes = "'\"",
            ignoresCase = true,
        )
    private val data = Language("true false null yes no on off", line = listOf("#"), open = null, close = null)
    private val json = Language("true false null")
    private val css = Language("important media supports keyframes from to root", line = emptyList())
    private val lua =
        Language(
            "and break do else elseif end false for function goto if in local nil not or repeat return then true until while",
            line = listOf("--"),
            open = null,
            close = null,
        )
    private val ruby =
        Language(
            "alias and begin break case class def do else elsif end ensure false for if in module next nil not or redo rescue retry return self " +
                "super then true undef unless until when while yield",
            line = listOf("#"),
            open = null,
            close = null,
        )
    private val markup = Language("", line = emptyList(), open = "<!--", close = "-->")

    private val languages: Map<String, Language> =
        listOf(
            rust to "rust rs",
            script to "javascript js jsx mjs cjs typescript ts tsx vue svelte",
            python to "python py",
            kotlin to "kotlin kt kts gradle",
            java to "java scala groovy",
            Language(C_LIKE) to "c h cpp c++ cc hpp cxx objc glsl hlsl wgsl",
            csharp to "csharp cs c#",
            go to "go golang",
            swift to "swift dart php",
            shell to "bash sh shell zsh fish console dockerfile docker makefile make cmake",
            powershell to "powershell ps1 pwsh",
            sql to "sql postgresql mysql sqlite",
            data to "yaml yml toml ini conf properties env",
            json to "json json5 jsonc jsonl",
            css to "css scss less qss",
            lua to "lua",
            ruby to "ruby rb",
            markup to "html xml svg qml",
        ).flatMap { (language, names) -> names.split(' ').map { it to language } }.toMap()

    /** The coloured parts of [code], in order and without overlap; none for a language that is not known. */
    fun of(code: String, language: String): List<Inked> {
        if (language == "diff" || language == "patch") return diff(code)
        val known = languages[language] ?: return emptyList()
        return read(code, known)
    }

    private fun diff(code: String): List<Inked> {
        val found = ArrayList<Inked>()
        var at = 0
        for (line in code.splitToSequence('\n')) {
            val ink =
                when {
                    line.startsWith("+++") || line.startsWith("---") || line.startsWith("@@") || line.startsWith("diff ") -> Ink.Meta
                    line.startsWith('+') -> Ink.Added
                    line.startsWith('-') -> Ink.Removed
                    else -> null
                }
            if (ink != null && line.isNotEmpty()) found += Inked(at, at + line.length, ink)
            at += line.length + 1
        }
        return found
    }

    private fun read(code: String, language: Language): List<Inked> {
        val found = ArrayList<Inked>()
        var at = 0

        fun ink(to: Int, ink: Ink) {
            found += Inked(at, to, ink)
            at = to
        }
        while (at < code.length) {
            val c = code[at]
            when {
                language.open != null && code.startsWith(language.open, at) -> {
                    val end = code.indexOf(language.close!!, at + language.open.length)
                    ink(if (end < 0) code.length else end + language.close.length, Ink.Comment)
                }

                language.line.any { code.startsWith(it, at) } && (at == 0 || code[at - 1].isWhitespace() || language.line[0] != "#") -> {
                    ink(code.indexOf('\n', at).let { if (it < 0) code.length else it }, Ink.Comment)
                }

                c in language.quotes -> {
                    ink(string(code, at, language.triple), Ink.String)
                }

                c.isDigit() && code.getOrNull(at - 1).let { it == null || !(it.isLetterOrDigit() || it in "._-") } -> {
                    var end = at + 1
                    while (end < code.length &&
                        (code[end].isLetterOrDigit() || code[end] == '_' || (code[end] == '.' && code.getOrNull(end + 1)?.isDigit() == true))
                    ) {
                        end++
                    }
                    ink(end, Ink.Number)
                }

                c == '@' || (c == '#' && language === rust) -> {
                    var end = at + 1
                    while (end < code.length && (code[end].isLetterOrDigit() || code[end] in "_[!")) end++
                    if (end > at + 1) ink(end, Ink.Meta) else at++
                }

                c.isLetter() || c == '_' -> {
                    var end = at + 1
                    while (end < code.length && (code[end].isLetterOrDigit() || code[end] == '_')) end++
                    val word = code.substring(at, end)
                    when {
                        (if (language.ignoresCase) word.lowercase() else word) in language.words -> ink(end, Ink.Keyword)
                        code.getOrNull(end) == '(' || (language === rust && code.getOrNull(end) == '!') -> ink(end, Ink.Function)
                        language !== shell && language !== data && word[0].isUpperCase() && word.any { it.isLowerCase() } -> ink(end, Ink.Type)
                        else -> at = end
                    }
                }

                else -> {
                    at++
                }
            }
        }
        return found
    }

    /** Where the string that begins at [from] ends. One that is not closed ends with its line, so that a quote in a text colours no more. */
    private fun string(code: String, from: Int, triple: Boolean): Int {
        val quote = code[from]
        if (triple && code.startsWith("$quote$quote$quote", from)) {
            val end = code.indexOf("$quote$quote$quote", from + 3)
            return if (end < 0) code.length else end + 3
        }
        var at = from + 1
        while (at < code.length) {
            when (code[at]) {
                '\\' -> at++
                quote -> return at + 1
                '\n' -> if (quote != '`') return at
            }
            at++
        }
        return code.length
    }
}
