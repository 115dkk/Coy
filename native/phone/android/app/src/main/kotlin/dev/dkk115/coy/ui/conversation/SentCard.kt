package dev.dkk115.coy.ui.conversation

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.Content
import dev.dkk115.coy.model.FileQuestion
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.Net
import dev.dkk115.coy.model.Parcel
import dev.dkk115.coy.model.SentFile
import dev.dkk115.coy.model.Turn
import dev.dkk115.coy.store.Passing
import dev.dkk115.coy.ui.files.FileEntry
import dev.dkk115.coy.ui.files.FileReplies
import dev.dkk115.coy.ui.files.FileSheet
import dev.dkk115.coy.ui.files.FilesActions
import dev.dkk115.coy.ui.files.GoingLine
import dev.dkk115.coy.ui.files.PastLine
import dev.dkk115.coy.ui.files.hasLanded
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.BesideLine
import dev.dkk115.coy.ui.parts.Card
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Hairline
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.Look
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.CoreText
import dev.dkk115.coy.words.amount
import dev.dkk115.coy.words.bytes
import dev.dkk115.coy.words.keptWords
import dev.dkk115.coy.words.questionWords
import dev.dkk115.coy.words.stageWords
import dev.dkk115.coy.words.text

/** What this phone knows of the files that the cards of a conversation are about, by the ids of their transfers. */
@Immutable
data class SentShown(
    val files: Map<String, Parcel> = emptyMap(),
    /** The computer has said what there is, so that one that is not among them is one that it has forgotten. */
    val known: Boolean = false,
    /** What has to be done about each by somebody else than the computer. */
    val turns: Map<String, Turn> = emptyMap(),
    val metered: Boolean = false,
    /** Bytes in a second, of those whose speed is steady. */
    val steady: Map<String, Long> = emptyMap(),
) {
    fun stands(file: SentFile, here: Boolean): Standing {
        if (file.transfer == null) return Standing.Kept(file.kept.orEmpty())
        val parcel = files[file.transfer]
        return when {
            // A computer tells each phone of its own files alone.
            !here -> Standing.Unsaid

            parcel != null -> Standing.Here(parcel, turns[file.transfer] ?: Turn.Nobody)

            known -> Standing.Forgotten

            else -> Standing.Unsaid
        }
    }
}

/** How a file stands that an agent has sent to a phone, or meant to. */
sealed interface Standing {
    /** It was not sent, for the reason that the core has this word for. */
    data class Kept(val why: String) : Standing

    /** Nobody has said it here. */
    data object Unsaid : Standing

    /** The computer does not know any more how it ended. */
    data object Forgotten : Standing

    data class Here(val file: Parcel, val turn: Turn) : Standing
}

/** [ids]: the transfers that the cards of a conversation at [computer] are about. */
internal fun sentShown(passing: Passing, steady: (Parcel) -> Long?, computer: Computer?, ids: Set<String>): SentShown {
    if (ids.isEmpty() || computer == null) return SentShown()
    val all = passing.files[computer.id]
    val files = all?.all.orEmpty().filter { it.comes && it.ref.id in ids }.associateBy { it.ref.id }
    return SentShown(
        files,
        // Of one that is not tried any more only those are kept that are over: nothing is said of the others.
        known = all?.known == true && computer.link !is Link.Ended,
        turns = files.mapValues { (_, file) -> passing.turn(file) },
        metered = passing.net == Net.Metered,
        steady = files.mapNotNull { (id, file) -> steady(file)?.let { id to it } }.toMap(),
    )
}

/** More files than this are folded: a card is not to push the answer below it out of sight. */
private const val FEW = 4

/**
 * The files that an agent has sent to a phone. For this phone the card is a way to each: it says what the page of the files says, and offers
 * the same. Of the files of another phone nothing can be told but which they are. [there]: the computer is.
 */
@Composable
internal fun SentCard(sent: Content.Sent, shown: SentShown, there: Boolean, actions: FilesActions, modifier: Modifier = Modifier) {
    val colors = Coy.colors
    val resources = LocalResources.current
    var whole by rememberSaveable { mutableStateOf(false) }
    var opened by remember { mutableStateOf<String?>(null) }
    val stands = sent.files.map { it to shown.stands(it, sent.here) }
    val phone = sent.phone ?: text(R.string.other_phone)
    Card(modifier, padding = 0.dp) {
        Row(
            Modifier.fillMaxWidth().padding(start = 20.dp, end = 16.dp, top = 11.dp, bottom = 9.dp).semantics(mergeDescendants = true) { heading() },
            Arrangement.spacedBy(12.dp),
        ) {
            BesideLine(Type.label) { Glyph(Icons.Phone, size = 17.dp, tint = colors.muted) }
            Text(listOf(text(R.string.send_to_phone), if (sent.here) text(R.string.this_phone) else phone).joinToString(CoreText.AND), style = Type.label)
        }
        Hairline()
        val few = if (whole || stands.size <= FEW) stands else stands.take(FEW)
        few.forEach { (file, standing) ->
            when (standing) {
                is Standing.Here -> {
                    OwnFile(standing, there, shown.steady[file.transfer], actions) { opened = file.transfer }
                }

                is Standing.Kept -> {
                    val decided = standing.why in DECIDED
                    FileEntry(file.name, if (decided) Icons.Close else Icons.Alert, if (decided) colors.muted else colors.warning, onClick = null) {
                        Text(resources.keptWords(standing.why), color = colors.muted, style = Type.body.breaking)
                    }
                }

                Standing.Unsaid, Standing.Forgotten -> {
                    FileEntry(file.name, Icons.File, colors.muted, onClick = null) {
                        val said = listOfNotNull(file.size?.let(resources::bytes), text(R.string.sent_forgotten).takeIf { standing == Standing.Forgotten })
                        if (said.isNotEmpty()) Text(said.joinToString(CoreText.AND), color = colors.muted, style = Type.meta.breaking)
                    }
                }
            }
        }
        if (few.size < stands.size) {
            Act("${text(R.string.show_more)} (+${stands.size - few.size})", { whole = true }, Modifier.padding(horizontal = 4.dp), Look.Bare)
        }
        val asked = stands.mapNotNull { (_, standing) -> (standing as? Standing.Here)?.takeIf { it.turn == Turn.Ask }?.file }
        if (asked.isNotEmpty()) Asking(FileQuestion(asked[0].ref.computer, comes = true, asked, shown.metered), actions)
        if (!sent.here && stands.any { it.second == Standing.Unsaid }) {
            Hairline()
            Text(
                text(R.string.sent_elsewhere, phone),
                Modifier.padding(horizontal = 20.dp, vertical = 11.dp),
                color = colors.muted,
                style = Type.meta.breaking,
            )
        }
    }
    val open = opened?.let(shown.files::get)
    if (open != null) FileSheet(open, waits = shown.turns[open.ref.id] == Turn.AwaitsWifi, from = null, actions, onClose = { opened = null })
}

/** That these were kept back was the person's own wish. */
private val DECIDED = setOf("declined", "stopped")

/** A file of this phone, as the page of the files has it. */
@Composable
private fun OwnFile(standing: Standing.Here, there: Boolean, perSecond: Long?, actions: FilesActions, onMore: () -> Unit) {
    val (file, turn) = standing
    val colors = Coy.colors
    val resources = LocalResources.current
    when {
        file.isOver -> {
            PastLine(file, actions, onMore.takeIf { file.hasLanded }, button = true)
        }

        file.isGoing && turn != Turn.Ask -> {
            GoingLine(file, waits = turn == Turn.AwaitsWifi, there, perSecond, actions, onMore)
        }

        // The question stands below all of them.
        else -> {
            FileEntry(file.name, Icons.Download, if (turn == Turn.Ask) colors.warning else colors.muted, onClick = null) {
                val amount = if (file.held > 0) resources.amount(file.held, file.size) else file.size?.let(resources::bytes)
                val state = resources.stageWords(file.stage, comes = true, there).takeIf { turn != Turn.Ask }
                Text(listOfNotNull(amount, state).joinToString(CoreText.AND), color = colors.muted, style = Type.meta.breaking)
            }
        }
    }
}

/** The question about the files of the card, answered right there. */
@Composable
private fun Asking(question: FileQuestion, actions: FilesActions) {
    val resources = LocalResources.current
    val words = remember(question, resources) { resources.questionWords(question, session = null) }
    Hairline()
    Column(Modifier.padding(start = 14.dp, end = 14.dp, top = 12.dp, bottom = 14.dp), Arrangement.spacedBy(3.dp), Alignment.Start) {
        Text(words.title, Modifier.padding(horizontal = 6.dp), style = Type.entry.breaking)
        // The name stands above, and how much there is of several does not.
        val what = if (question.files.size > 1) words.what else words.note
        if (what != null) Text(what, Modifier.padding(horizontal = 6.dp), color = Coy.colors.muted, style = Type.body.breaking)
        FileReplies(question, { actions.answer(question, it) }, Modifier.padding(top = 9.dp))
    }
}
