package dev.dkk115.coy.markdown

/** A piece of a Markdown text that is laid out by itself. A list is one block for each of its entries, so that a long one is not laid out at once. */
sealed interface Block {
    data class Paragraph(val words: Words) : Block

    data class Heading(val level: Int, val words: Words) : Block

    data class Code(val language: String, val code: String) : Block

    data class Quote(val blocks: List<Block>) : Block

    /** [close]: there is no blank line between this entry and the one before it. */
    data class Entry(val mark: Mark, val blocks: List<Block>, val close: Boolean) : Block

    data class Table(val head: List<Words>, val rows: List<List<Words>>, val sides: List<Side>) : Block

    data object Rule : Block
}

sealed interface Mark {
    data object Bullet : Mark

    data class Number(val number: Int) : Mark

    data class Task(val done: Boolean) : Mark
}

enum class Side { Start, Centre, End }

/** Text with what is special about parts of it. */
data class Words(val text: String, val spans: List<Span> = emptyList())

data class Span(val from: Int, val to: Int, val style: Style) {
    sealed interface Style {
        data object Strong : Style

        data object Emphasis : Style

        data object Struck : Style

        data object Code : Style

        data class Link(val url: String) : Style
    }
}

/** The first sentence or two of an answer, without the marks of Markdown. */
fun plainWords(markdown: String): String = markdown
    .lineSequence()
    .map { it.trim().trimStart('#', '>', '-', '*', ' ') }
    .filter { it.isNotEmpty() && !it.startsWith("```") && !it.startsWith("|") }
    .joinToString(" ")
    .replace("**", "")
    .replace("`", "")
    .take(240)
