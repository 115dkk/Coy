package dev.dkk115.coy.model

import dev.dkk115.coy.markdown.Block
import dev.dkk115.coy.markdown.MarkdownText

/** A piece of the side chat that is laid out by itself, as those of a conversation are ([Cell]). */
sealed interface SideCell {
    /** Stays the same while the cell is there. */
    val key: String

    data class Question(override val key: String, val words: String) : SideCell

    /** A block of the answer. [starts]: it is the first one. */
    data class Prose(override val key: String, val block: Block, val starts: Boolean) : SideCell

    /**
     * What stands below the answer: that it still comes, why there is no more of it, and what can be done with it. [answered]: there are words
     * above it.
     */
    data class End(override val key: String, val exchange: SideExchange, val answered: Boolean) : SideCell
}

/** Makes cells of the exchanges, and keeps those that have not changed. One for each side chat, on one thread at a time. */
class SideCells {
    private class Read(val text: MarkdownText, var exchange: SideExchange, var cells: List<SideCell>)

    private var read = HashMap<String, Read>()

    fun of(chat: SideChat): List<SideCell> {
        val kept = HashMap<String, Read>(read.size)
        val cells = ArrayList<SideCell>()
        for (exchange in chat.exchanges + listOfNotNull(chat.sending?.let(::sent))) {
            val known = read[exchange.id]
            val now =
                if (known != null && known.exchange == exchange) {
                    known
                } else {
                    val text = known?.text ?: MarkdownText(files = true)
                    Read(text, exchange, cells(exchange, text, known?.cells.orEmpty()))
                }
            kept[exchange.id] = now
            cells += now.cells
        }
        read = kept
        return cells
    }

    private fun cells(exchange: SideExchange, text: MarkdownText, before: List<SideCell>): List<SideCell> {
        val blocks = text.read(exchange.linked ?: exchange.answer, growing = exchange.state == SideState.Running)
        val prose =
            blocks.mapIndexed { place, block ->
                val same = before.getOrNull(place + 1) as? SideCell.Prose
                same?.takeIf { it.block === block } ?: SideCell.Prose("${exchange.id}/$place", block, starts = place == 0)
            }
        return listOf(SideCell.Question("${exchange.id}/question", exchange.question.trim())) + prose +
            SideCell.End("${exchange.id}/end", exchange, answered = prose.isNotEmpty())
    }

    private companion object {
        /** The question that the computer has not taken yet, as an exchange like the others. No other has an empty name. */
        fun sent(question: String) = SideExchange("", question, 0, "", SideState.Running, null, "")
    }
}
