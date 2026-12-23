package dev.dkk115.coy.ui.settings

import androidx.annotation.RawRes
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.markdown.Block
import dev.dkk115.coy.markdown.MarkdownText
import dev.dkk115.coy.markdown.Words
import dev.dkk115.coy.ui.conversation.BlockView
import dev.dkk115.coy.ui.parts.CoyMark
import dev.dkk115.coy.ui.parts.Edge
import dev.dkk115.coy.ui.parts.Hairline
import dev.dkk115.coy.ui.parts.Line
import dev.dkk115.coy.ui.parts.Lines
import dev.dkk115.coy.ui.parts.TopBar
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text
import dev.dkk115.coy.ui.parts.Column as ReadingColumn

/** The texts that come with the app. What they are called is the same in every language. */
enum class Licence(
    val title: String,
    @RawRes val file: Int,
) {
    Parts("NOTICE", R.raw.notice),
    Apache("Apache License 2.0", R.raw.apache_2_0),
    Mozilla("Mozilla Public License 2.0", R.raw.stylua_mpl_2_0),
    Fonts("SIL Open Font License 1.1", R.raw.desktop_fonts_ofl_1_1),
}

/** What Coy is, which version this is, and what it is made of. [knock]: the way in for developers, in a debug build. */
@Composable
fun AboutScreen(version: String, onLicence: (Licence) -> Unit, onBack: () -> Unit, modifier: Modifier = Modifier, knock: Modifier = Modifier) {
    SettingsPage(text(R.string.about), onBack, modifier) {
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            CoyMark(Modifier.padding(bottom = 4.dp).size(40.dp))
            Text(text(R.string.welcome_what), style = Type.reading)
        }
        Lines({ Line(text(R.string.version), knock, under = version) })
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(text(R.string.licenses), color = Coy.colors.muted, style = Type.label)
            Lines(*Licence.entries.map { one -> @Composable { Line(one.title) { onLicence(one) } } }.toTypedArray())
        }
    }
}

/** One of the texts. The notice is Markdown, with a table too wide for a phone: each of its rows is an entry here. */
@Composable
fun LicenceScreen(licence: Licence, onBack: () -> Unit, modifier: Modifier = Modifier) {
    val resources = LocalResources.current
    val blocks = remember(licence, resources) { blocksOf(licence, resources.openRawResource(licence.file).bufferedReader().use { it.readText() }) }
    Column(modifier.fillMaxSize().background(Coy.colors.sheet).windowInsetsPadding(WindowInsets.safeDrawing)) {
        TopBar(licence.title, text(R.string.back), onBack)
        Hairline()
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(Edge), horizontalAlignment = Alignment.CenterHorizontally) {
            for (block in blocks) {
                if (block is Block.Table) {
                    items(block.rows) { row ->
                        Column(Modifier.widthIn(max = ReadingColumn).fillMaxWidth().padding(vertical = 7.dp), Arrangement.spacedBy(1.dp)) {
                            BlockView(Block.Paragraph(row.first()), style = Type.body)
                            Text(row.drop(1).joinToString("\n") { it.text }, color = Coy.colors.muted, style = Type.meta)
                        }
                    }
                } else {
                    item { BlockView(block, Modifier.widthIn(max = ReadingColumn).padding(vertical = 6.dp), Type.body) }
                }
            }
        }
    }
}

private val DRAWN = Regex("[=-]{3,}")

private fun blocksOf(licence: Licence, text: String): List<Block> {
    if (licence == Licence.Parts) return MarkdownText().read(text)
    // A licence is broken into lines for a page of eighty letters. A paragraph finds its own lines on a phone,
    // and its title needs none drawn under it.
    return text.trim().split(Regex("\\n[ \\t]*\\n")).map { part ->
        val lines = part.lines().map { it.trim() }.filterNot { DRAWN.matches(it) }
        Block.Paragraph(Words(lines.joinToString(" ")))
    }
}
