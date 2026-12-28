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
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.markdown.Block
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
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import dev.dkk115.coy.ui.parts.Column as ReadingColumn

/** The texts that come with the app. What they are called is the same in every language. */
enum class Licence(
    val title: String,
    @RawRes val file: Int,
) {
    Parts("NOTICE", R.raw.notice),
    Crates("NOTICE (Rust)", R.raw.rust_crates_phone_notice),
    Apache("Apache License 2.0", R.raw.apache_2_0),
    Mit("MIT License", R.raw.mit),
    Mozilla("Mozilla Public License 2.0", R.raw.mpl_2_0),
    Fonts("SIL Open Font License 1.1", R.raw.desktop_fonts_ofl_1_1),
}

/**
 * What Coy is, which version this is, and what it is made of. [knock]: the way in for developers, in a debug build. [updating]: null in an app
 * that does not renew itself.
 */
@Composable
fun AboutScreen(
    version: String,
    onLicence: (Licence) -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    knock: Modifier = Modifier,
    updating: Updating? = null,
    updates: UpdateActions = UpdateActions(),
) {
    SettingsPage(text(R.string.about), onBack, modifier) {
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            CoyMark(Modifier.padding(bottom = 4.dp).size(40.dp))
            Text(text(R.string.welcome_what), style = Type.reading)
        }
        Lines({ Line(text(R.string.version), knock, under = version) })
        if (updating != null) UpdateGroup(updating, updates)
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(text(R.string.licenses), color = Coy.colors.muted, style = Type.label)
            Lines(*Licence.entries.map { one -> @Composable { Line(one.title) { onLicence(one) } } }.toTypedArray())
        }
    }
}

/** One of the texts. The longest has some two thousand lines, so it is read beside the screen and laid out as far as it is seen. */
@Composable
internal fun LicenceRoute(licence: Licence, onBack: () -> Unit) {
    val resources = LocalResources.current
    val pieces by produceState(emptyList<Piece>(), licence, resources) {
        value = withContext(Dispatchers.Default) { licence.read(resources) }
    }
    LicenceScreen(licence.title, pieces, onBack)
}

@Composable
internal fun LicenceScreen(title: String, pieces: List<Piece>, onBack: () -> Unit, modifier: Modifier = Modifier) {
    Column(modifier.fillMaxSize().background(Coy.colors.sheet).windowInsetsPadding(WindowInsets.safeDrawing)) {
        TopBar(title, text(R.string.back), onBack)
        Hairline()
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(Edge), horizontalAlignment = Alignment.CenterHorizontally) {
            items(pieces, contentType = { it::class }) { piece ->
                val column = Modifier.widthIn(max = ReadingColumn).fillMaxWidth()
                when (piece) {
                    is Piece.Part -> {
                        Column(column.padding(vertical = 7.dp), Arrangement.spacedBy(1.dp)) {
                            BlockView(Block.Paragraph(piece.name), style = Type.body)
                            if (piece.under.isNotEmpty()) Text(piece.under, color = Coy.colors.muted, style = Type.meta)
                        }
                    }

                    is Piece.Written -> {
                        BlockView(piece.block, column.padding(vertical = 6.dp), Type.body)
                    }
                }
            }
        }
    }
}
