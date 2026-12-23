package dev.dkk115.coy.ui.settings

import android.content.res.Resources
import dev.dkk115.coy.markdown.Block
import dev.dkk115.coy.markdown.MarkdownText
import dev.dkk115.coy.markdown.Words

/** What a licence or a notice consists of on a phone. */
internal sealed interface Piece {
    data class Written(val block: Block) : Piece

    /** Something that the app carries: its name, and what is to be said of it. */
    data class Part(val name: Words, val under: String) : Piece
}

internal fun Licence.read(resources: Resources): List<Piece> {
    val text = resources.openRawResource(file).bufferedReader().use { it.readText() }
    return if (this == Licence.Parts) marked(text) else plain(text)
}

/** The notice of the app is Markdown, with a table too wide for a phone: each of its rows is an entry. */
private fun marked(text: String): List<Piece> = MarkdownText().read(text).flatMap { block ->
    if (block is Block.Table) {
        block.rows.map { row -> Piece.Part(row.first(), row.drop(1).joinToString("\n") { it.text }) }
    } else {
        listOf(Piece.Written(block))
    }
}

/**
 * The others are text for a page of eighty letters. A paragraph finds its own lines on a phone, and a title needs none drawn under it. In the
 * list of crates each has its line, and what is indented below it belongs to it.
 */
internal fun plain(text: String): List<Piece> {
    val pieces = ArrayList<Piece>()
    var listing = false
    for (part in text.trim().split(BLANK)) {
        val title = part.removePrefix(TITLE).takeIf { it != part }?.trim()
        if (title != null) {
            listing = title == CRATES
            pieces += Piece.Written(Block.Heading(2, Words(title)))
        } else if (listing) {
            part.split(NEXT_CRATE).mapTo(pieces) { crate ->
                val lines = crate.lines().map { it.trim() }
                Piece.Part(Words(lines.first()), lines.drop(1).joinToString("\n"))
            }
        } else {
            val words = part.lines().map { it.trim() }.filterNot { DRAWN.matches(it) }.joinToString(" ")
            if (words.isNotEmpty()) pieces += Piece.Written(Block.Paragraph(Words(words)))
        }
    }
    return pieces
}

private val BLANK = Regex("\\n(?:[ \\t]*\\n)+")
private val DRAWN = Regex("[=-]{3,}")
private val NEXT_CRATE = Regex("\\n(?=\\S)")
private const val TITLE = "## "
private const val CRATES = "Crates"
