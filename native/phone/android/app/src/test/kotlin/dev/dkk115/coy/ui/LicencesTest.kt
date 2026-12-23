package dev.dkk115.coy.ui

import android.content.Context
import androidx.test.core.app.ApplicationProvider
import dev.dkk115.coy.markdown.Block
import dev.dkk115.coy.ui.settings.Licence
import dev.dkk115.coy.ui.settings.Piece
import dev.dkk115.coy.ui.settings.read
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37])
class LicencesTest {
    private val resources = ApplicationProvider.getApplicationContext<Context>().resources

    private fun words(licence: Licence) = resources.openRawResource(licence.file).bufferedReader().readText().split(Regex("\\s+")).filter { it.isNotEmpty() }

    private fun Piece.text() = when (this) {
        is Piece.Part -> "${name.text} $under"
        is Piece.Written -> ((block as? Block.Paragraph)?.words ?: (block as Block.Heading).words).text
    }

    @Test
    fun `not a word of a licence is lost on the way to the screen`() {
        for (licence in Licence.entries - Licence.Parts) {
            val shown = licence.read(resources).joinToString(" ") { it.text() }.split(Regex("\\s+"))
            val written = words(licence).filterNot { it == "##" || Regex("[=-]{3,}").matches(it) }
            assertEquals(licence.title, written, shown.filterNot { Regex("[=-]{3,}").matches(it) })
        }
    }

    @Test
    fun `each crate is an entry of its own`() {
        val crates = Licence.Crates.read(resources).filterIsInstance<Piece.Part>()
        assertTrue("${crates.size}", crates.size > 100)
        val uniffi = crates.single { it.name.text.startsWith("uniffi ") }
        assertTrue(uniffi.name.text, "MPL-2.0" in uniffi.name.text)
        assertTrue("whoever holds the rights is named", crates.all { it.under.isNotEmpty() })
    }
}
