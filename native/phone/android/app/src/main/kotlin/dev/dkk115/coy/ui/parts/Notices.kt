package dev.dkk115.coy.ui.parts

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.core.BookTrouble
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.text

/** Something that is wrong, what the person can do, and the button for it. [last]: when it was last right. */
@Composable
fun Notice(what: String, how: String?, modifier: Modifier = Modifier, button: String? = null, onClick: () -> Unit = {}, last: String? = null) {
    Card(modifier) {
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            BesideLine(Type.entry) { Glyph(Icons.Alert, tint = Coy.colors.warning) }
            Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
                Facts(facts(what, last), style = Type.entry.breaking)
                if (how != null) Text(how, color = Coy.colors.muted, style = Type.body.breaking)
            }
        }
        if (button != null) Act(button, onClick, Modifier.fillMaxWidth().padding(top = 12.dp))
    }
}

/** What was wrong with the file of the computers. A damaged one is told once; the others stay for as long as they are so. */
@Composable
fun TroubleCard(trouble: BookTrouble, onRead: () -> Unit, modifier: Modifier = Modifier) = when (trouble) {
    BookTrouble.Damaged -> Notice(text(R.string.book_damaged), text(R.string.book_damaged_why), modifier, text(R.string.ok), onRead)
    BookTrouble.Newer -> Notice(text(R.string.app_must_update), text(R.string.book_newer_why), modifier)
    BookTrouble.Closed -> Notice(text(R.string.book_closed), text(R.string.book_closed_why), modifier)
}
