package dev.dkk115.coy.markdown

import org.commonmark.ext.autolink.AutolinkExtension
import org.commonmark.ext.gfm.strikethrough.Strikethrough
import org.commonmark.ext.gfm.strikethrough.StrikethroughExtension
import org.commonmark.ext.gfm.tables.TableBlock
import org.commonmark.ext.gfm.tables.TableCell
import org.commonmark.ext.gfm.tables.TableHead
import org.commonmark.ext.gfm.tables.TableRow
import org.commonmark.ext.gfm.tables.TablesExtension
import org.commonmark.ext.task.list.items.TaskListItemMarker
import org.commonmark.ext.task.list.items.TaskListItemsExtension
import org.commonmark.node.BlockQuote
import org.commonmark.node.BulletList
import org.commonmark.node.Emphasis
import org.commonmark.node.FencedCodeBlock
import org.commonmark.node.HardLineBreak
import org.commonmark.node.HtmlBlock
import org.commonmark.node.HtmlInline
import org.commonmark.node.Image
import org.commonmark.node.IndentedCodeBlock
import org.commonmark.node.Link
import org.commonmark.node.LinkReferenceDefinition
import org.commonmark.node.ListBlock
import org.commonmark.node.ListItem
import org.commonmark.node.Node
import org.commonmark.node.OrderedList
import org.commonmark.node.Paragraph
import org.commonmark.node.SoftLineBreak
import org.commonmark.node.StrongEmphasis
import org.commonmark.node.Text
import org.commonmark.node.ThematicBreak
import org.commonmark.parser.IncludeSourceSpans
import org.commonmark.parser.Parser
import org.commonmark.node.Code as InlineCode
import org.commonmark.node.Heading as HeadingNode

/**
 * A Markdown text that grows at its end, as blocks.
 *
 * What was read stays as it is: appended text can only change the blocks that are still open, and those are the last ones. So a piece of a
 * reply costs the same at its beginning and after a hundred paragraphs, and a list of the blocks lays only the last one out again.
 *
 * [files]: it comes from a computer, where a path in it leads to a file. Anywhere else a path leads to nothing and is no link.
 */
class MarkdownText(files: Boolean = false) {
    private val leads: Leads = if (files) ({ isOfWeb(it) || mayBeFile(it) }) else ::isOfWeb
    private var text = ""
    private var growing = false
    private var parts: List<Part> = emptyList()

    var blocks: List<Block> = emptyList()
        private set

    /** The blocks of one node at the top of the document, and where in the text it begins. */
    private class Part(val from: Int, val blocks: List<Block>)

    /** Reads [next]. [growing]: more is to come, so that emphasis which is not closed yet is shown as if it were. */
    fun read(next: String, growing: Boolean = false): List<Block> {
        if (next == text && growing == this.growing) return blocks
        val appended = next.startsWith(text)
        // Two, since a line that is still being written can look like a block of its own and then belong to the one before it: `2` after a
        // numbered list becomes `2.`, its next entry. What was closed only for the looks of it is read again too.
        val kept = if (appended) parts.dropLast(OPEN) else emptyList()
        val from = if (appended && parts.size > OPEN) parts[parts.size - OPEN].from else 0
        parts = kept + parse(next, from, growing)
        text = next
        this.growing = growing
        blocks = parts.flatMap { it.blocks }
        return blocks
    }

    private fun parse(whole: String, from: Int, growing: Boolean): List<Part> {
        val rest = whole.substring(from).let { if (growing) closed(it) else it }
        val found = ArrayList<Part>()
        var node = PARSER.parse(rest).firstChild
        while (node != null) {
            val at = node.sourceSpans.firstOrNull()?.inputIndex ?: 0
            // The span begins after the indentation, which says how much of the lines below belongs to the block.
            val line = rest.lastIndexOf('\n', at - 1) + 1
            val made = blocks(node, leads)
            if (made.isNotEmpty()) found += Part(from + line, made)
            node = node.next
        }
        return found
    }

    private companion object {
        const val OPEN = 2

        val PARSER: Parser =
            Parser
                .builder()
                .extensions(
                    listOf(
                        TablesExtension.create(),
                        StrikethroughExtension.create(),
                        AutolinkExtension.create(),
                        TaskListItemsExtension.create(),
                    ),
                ).includeSourceSpans(IncludeSourceSpans.BLOCKS)
                .build()
    }
}

/** The text with the emphasis or the code closed that its last paragraph has begun, so that the marks do not flash up while it is written. */
internal fun closed(text: String): String {
    val last = text.lastIndexOf("\n\n").let { if (it < 0) text else text.substring(it) }
    if (FENCE.findAll(text).count() % 2 == 1) return text
    val line = last.trimEnd()
    val ticks = line.count { it == '`' }
    if (ticks % 2 == 1) return if (line.endsWith('`')) line.dropLast(1).let { text.substring(0, text.length - last.length) + it } else "$text`"
    val open = line.windowed(2).count { it == "**" }
    if (open % 2 == 1) {
        val start = text.substring(0, text.length - last.length)
        return if (line.endsWith("**")) start + line.dropLast(2) else start + line.removeSuffix("*") + "**"
    }
    return text
}

private val FENCE = Regex("^ {0,3}(```|~~~)", RegexOption.MULTILINE)

/** Whether an address is shown as a link. */
private typealias Leads = (String) -> Boolean

private fun Node.children(): Sequence<Node> = generateSequence(firstChild) { it.next }

private fun blocksIn(parent: Node, leads: Leads): List<Block> = parent.children().flatMap { blocks(it, leads) }.toList()

private fun blocks(node: Node, leads: Leads): List<Block> = when (node) {
    is Paragraph -> {
        listOf(Block.Paragraph(words(node, leads)))
    }

    is HeadingNode -> {
        listOf(Block.Heading(node.level, words(node, leads)))
    }

    is FencedCodeBlock -> {
        listOf(Block.Code(node.info.orEmpty().trim().substringBefore(' ').lowercase(), node.literal.removeSuffix("\n")))
    }

    is IndentedCodeBlock -> {
        listOf(Block.Code("", node.literal.removeSuffix("\n")))
    }

    is BlockQuote -> {
        listOf(Block.Quote(blocksIn(node, leads)))
    }

    is BulletList -> {
        entries(node, leads) { Mark.Bullet }
    }

    is OrderedList -> {
        (node.markerStartNumber ?: 1).let { first -> entries(node, leads) { Mark.Number(first + it) } }
    }

    is TableBlock -> {
        listOf(table(node, leads))
    }

    is ThematicBreak -> {
        listOf(Block.Rule)
    }

    // A phone shows no HTML. What it says may still matter, so it stands there as it was written.
    is HtmlBlock -> {
        node.literal.trim().let { if (it.startsWith("<!--")) emptyList() else listOf(Block.Paragraph(Words(it))) }
    }

    is LinkReferenceDefinition -> {
        emptyList()
    }

    else -> {
        emptyList()
    }
}

private fun entries(list: ListBlock, leads: Leads, mark: (Int) -> Mark): List<Block> = list
    .children()
    .filterIsInstance<ListItem>()
    .mapIndexed { place, item ->
        val task = item.children().firstNotNullOfOrNull { it as? TaskListItemMarker }
        Block.Entry(task?.let { Mark.Task(it.isChecked) } ?: mark(place), blocksIn(item, leads), close = list.isTight && place > 0)
    }.toList()

private fun table(node: TableBlock, leads: Leads): Block {
    val head = ArrayList<Words>()
    val sides = ArrayList<Side>()
    val rows = ArrayList<List<Words>>()
    for (part in node.children()) {
        for (row in part.children().filterIsInstance<TableRow>()) {
            val cells = row.children().filterIsInstance<TableCell>().toList()
            if (part is TableHead) {
                cells.mapTo(head) { words(it, leads) }
                cells.mapTo(sides) {
                    when (it.alignment) {
                        TableCell.Alignment.CENTER -> Side.Centre
                        TableCell.Alignment.RIGHT -> Side.End
                        else -> Side.Start
                    }
                }
            } else {
                rows += cells.map { words(it, leads) }
            }
        }
    }
    return Block.Table(head, rows, sides)
}

private fun words(parent: Node, leads: Leads): Words {
    val text = StringBuilder()
    val spans = ArrayList<Span>()

    fun write(node: Node) {
        val from = text.length

        fun within(style: Span.Style?) {
            node.children().forEach(::write)
            if (style != null && text.length > from) spans += Span(from, text.length, style)
        }
        when (node) {
            is Text -> {
                text.append(node.literal)
            }

            is InlineCode -> {
                text.append(node.literal)
                spans += Span(from, text.length, Span.Style.Code)
            }

            is SoftLineBreak -> {
                text.append(' ')
            }

            is HardLineBreak -> {
                text.append('\n')
            }

            is HtmlInline -> {
                if (BREAK.matches(node.literal)) text.append('\n') else text.append(node.literal)
            }

            is StrongEmphasis -> {
                within(Span.Style.Strong)
            }

            is Emphasis -> {
                within(Span.Style.Emphasis)
            }

            is Strikethrough -> {
                within(Span.Style.Struck)
            }

            is Link -> {
                within(node.destination.takeIf(leads)?.let(Span.Style::Link))
            }

            // The picture itself lies on the computer or somewhere in the net: its description says what it shows, or else its name.
            is Image -> {
                val link = node.destination.takeIf(leads)?.let(Span.Style::Link)
                within(link)
                if (link != null && text.length == from) {
                    text.append(node.destination.substringAfterLast('/'))
                    spans += Span(from, text.length, link)
                }
            }

            else -> {
                within(null)
            }
        }
    }
    parent.children().forEach(::write)
    return Words(text.toString().trimEnd(), spans)
}

private val BREAK = Regex("<br\\s*/?>", RegexOption.IGNORE_CASE)

/** Whether a phone can open the address by itself. */
private fun isOfWeb(url: String): Boolean = listOf("https://", "http://", "mailto:").any { url.startsWith(it, ignoreCase = true) }

/** Whether the address may be the path of a file. Which file and which line it is, the library says once it is pressed (`file_link`). */
internal fun mayBeFile(url: String): Boolean {
    if (url.isEmpty() || url[0] == '#' || url[0] == '?' || url.startsWith("//")) return false
    val scheme = SCHEME.find(url)?.groupValues?.get(1)?.lowercase() ?: return true
    // `C:/a.rs` begins with a drive, and `a.rs:12` ends with a line.
    val hasLine = url.getOrNull(scheme.length + 1)?.isDigit() == true && ('.' in scheme || scheme in NAMES)
    return scheme == "file" || scheme.length == 1 || hasLine
}

private val SCHEME = Regex("^([A-Za-z][A-Za-z0-9+.-]*):")
private val NAMES = setOf("makefile", "dockerfile", "license", "readme")
