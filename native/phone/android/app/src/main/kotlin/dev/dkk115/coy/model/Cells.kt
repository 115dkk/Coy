package dev.dkk115.coy.model

import dev.dkk115.coy.markdown.Block
import dev.dkk115.coy.markdown.MarkdownText
import dev.dkk115.coy.store.namedIn

/**
 * A piece of a conversation that is laid out by itself. A row of the core can be many: a long answer is one for each of its paragraphs, so
 * that only what is on the screen is laid out, and only the end of an answer that is being written changes.
 */
sealed interface Cell {
    /** Stays the same while the cell is there. */
    val key: String

    data class Bubble(
        override val key: String,
        val text: String,
        val attached: List<String>,
        val at: Long?,
        val thumbnails: List<String?> = emptyList(),
        val returns: Boolean = false,
        val skills: List<String> = emptyList(),
        val from: Sender? = null,
    ) : Cell

    /** [starts]: it begins a part of the answer. */
    data class Prose(override val key: String, val block: Block, val starts: Boolean) : Cell

    /** What the agent did between two parts of its answer: calls of tools, and what it thought. */
    data class Steps(override val key: String, val rows: List<Row>) : Cell {
        val tools: Int get() = rows.count { it.content is Content.Tool }
        val running: Boolean get() = rows.any { it.runs() }
    }

    /** Work that was given to a sub-agent. */
    data class Helper(override val key: String, val row: Row, val tool: Content.Tool, val agent: Agent) : Cell

    /** Files that an agent has sent to a phone. They go on after the call is over, so they are a card and no step. */
    data class Sent(override val key: String, val sent: Content.Sent) : Cell

    /** [reply]: all that the turn answered, to be copied. [branches]: a new conversation can go on from it. [worked]: it did more than to answer. */
    data class End(override val key: String, val end: Content.TurnEnd, val reply: String, val worked: Boolean, val at: Long?, val branches: Boolean = false) :
        Cell

    /** Something that happened to the conversation as a whole. */
    data class Break(override val key: String, val content: Content) : Cell

    data class Notice(override val key: String, val notice: Content.Notice) : Cell

    data class Line(override val key: String, val facts: List<String>) : Cell

    /** A run of an automation had nothing to tell. */
    data class NothingNew(override val key: String) : Cell
}

private fun Row.runs(): Boolean = when (val it = content) {
    is Content.Tool -> it.state == ToolState.Running
    is Content.Thought -> it.running
    else -> false
}

/** Makes cells of rows, and keeps those of the rows that have not changed. One for each conversation, on one thread at a time. */
class Cells {
    private class Read(val text: MarkdownText, var content: Content.Reply, var growing: Boolean, var cells: List<Cell.Prose>)

    private var read = HashMap<String, Read>()

    fun of(conversation: Conversation): List<Cell> {
        val rows = conversation.rows
        val working = conversation.about?.working == true
        val cells = ArrayList<Cell>(rows.size)
        val kept = HashMap<String, Read>(read.size)
        val steps = ArrayList<Row>()
        val reply = StringBuilder()
        var branches = false
        var used = false

        fun fold() {
            if (steps.isEmpty()) return
            cells += Cell.Steps("steps/${steps[0].id}", steps.toList())
            steps.clear()
        }
        rows.forEachIndexed { place, row ->
            when (val content = row.content) {
                is Content.Tool -> {
                    used = true
                    if (content.agent != null) {
                        fold()
                        cells += Cell.Helper(row.id, row, content, content.agent)
                    } else {
                        steps += row
                    }
                    return@forEachIndexed
                }

                is Content.Thought -> {
                    if (content.running || content.text.isNotBlank() || content.line != null) steps += row
                    return@forEachIndexed
                }

                // The core makes the row before it has a word for it.
                is Content.Reply -> {
                    if (content.text.isBlank()) return@forEachIndexed
                }

                else -> {}
            }
            fold()
            when (val content = row.content) {
                is Content.Person -> {
                    // A core that was ended has not closed its turn.
                    reply.clear()
                    branches = false
                    used = false
                    val (text, files) = namedIn(content.text.trim(), several = content.sentAs.size > 1)
                    cells += Cell.Bubble(row.id, text, content.attached + files, row.at, content.thumbnails, content.returns, content.skills, content.from)
                }

                is Content.Reply -> {
                    cells += prose(row.id, content, growing = working && place == rows.lastIndex, kept)
                    if (reply.isNotEmpty()) reply.append("\n\n")
                    reply.append(content.text.trim())
                    // The computer goes on from the last one.
                    branches = content.branches
                }

                is Content.TurnEnd -> {
                    val worked = used || (content.tools ?: 0) > 0 || content.changes?.files.orEmpty().isNotEmpty()
                    cells += Cell.End(row.id, content, reply.toString(), worked, row.at, branches)
                    reply.clear()
                    branches = false
                    used = false
                }

                is Content.Sent -> {
                    used = true
                    cells += Cell.Sent(row.id, content)
                }

                is Content.Compacted, Content.Cleared, is Content.ModelChanged, Content.Forked -> {
                    cells += Cell.Break(row.id, content)
                }

                is Content.Notice -> {
                    cells += Cell.Notice(row.id, content)
                }

                is Content.Line -> {
                    cells += Cell.Line(row.id, content.facts)
                }

                Content.NothingNew -> {
                    cells += Cell.NothingNew(row.id)
                }

                is Content.Tool, is Content.Thought -> {}
            }
        }
        fold()
        read = kept
        return cells
    }

    private fun prose(id: String, content: Content.Reply, growing: Boolean, kept: HashMap<String, Read>): List<Cell.Prose> {
        val known = read[id] ?: Read(MarkdownText(files = true), Content.Reply(""), growing, emptyList())
        kept[id] = known
        if (known.content !== content || known.growing != growing) {
            val before = known.cells
            known.content = content
            known.growing = growing
            known.cells =
                known.text.read(content.linked ?: content.text, growing).mapIndexed { place, block ->
                    before.getOrNull(place)?.takeIf { it.block === block } ?: Cell.Prose("$id/$place", block, starts = place == 0)
                }
        }
        return known.cells
    }
}
