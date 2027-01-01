package dev.dkk115.coy.ui.parts

import android.content.res.Resources
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Asks
import dev.dkk115.coy.model.Change
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.Decision
import dev.dkk115.coy.model.Fate
import dev.dkk115.coy.model.Given
import dev.dkk115.coy.model.Handing
import dev.dkk115.coy.model.Prompt
import dev.dkk115.coy.model.Request
import dev.dkk115.coy.model.Say
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.Action
import dev.dkk115.coy.words.counted
import dev.dkk115.coy.words.text

/** What a request is about, in two or three words. */
@Composable
@ReadOnlyComposable
fun Asks.name(): String = when (this) {
    is Asks.Leave -> {
        Action.of(tool)?.let { text(it.noun) } ?: tool.removePrefix("mcp__").replace("__", " \u203a ")
    }

    is Asks.Questions -> {
        if (questions.size == 1) questions[0].header ?: counted(R.plurals.questions, 1) else counted(R.plurals.questions, questions.size)
    }

    is Asks.Command -> {
        text(title)
    }

    is Asks.AtTheComputer -> {
        text(R.string.permission_request)
    }
}

/** What a command wants of the person, as the desktop's card says it. */
val Asks.Command.title: Int
    get() =
        when {
            !sure -> R.string.command_maybe
            !takesAnswer -> R.string.command_waits
            kind == Prompt.Password -> R.string.enter_password
            kind == Prompt.Code -> R.string.enter_code
            kind == Prompt.YesNo -> R.string.command_yes_no
            else -> R.string.command_answer
        }

/** What it is about, and whom it goes to. */
@Composable
@ReadOnlyComposable
fun Asks.facts(): List<Fact> = facts(name()) + listOfNotNull((this as? Asks.Leave)?.receiver).map { Fact(it, givesWay = true) }

/** The name of the phone that files are to be sent to. The person may have several, and somebody else's may be among them. */
val Asks.Leave.receiver: String? get() = phone.takeIf { Action.of(tool) == Action.Phone }

/** What the core asks before a file goes to a phone that can hold a secret (`SECRET_QUESTION` in send_to_phone.rs): always the same sentence. */
internal const val SECRET_QUESTION = "This can hold passwords, keys or other credentials. Send it to your phone?"

/** What the core asks before an agent uses the person's own Firefox (own_browser.rs): for a site, and for the tab in front. */
internal const val OWN_SITE_QUESTION =
    "The agent wants to open this site in your Firefox and act there with your sign-ins. Coy starts Firefox if it is closed. " +
        "If you always allow it, Coy does not ask about this site again."
internal const val OWN_TAB_QUESTION = "The agent wants to use the tab that is in front in your Firefox and act there with your sign-ins."

/** What the core asks before sessions are deleted (`deletion_question` in setup/mod.rs): the sentence of the settings page with its days. */
internal const val DELETION_QUESTION =
    "A session is deleted for good {{days}} days after it was archived. Those archived longer ago are deleted the next time nobody uses " +
        "the computer. This cannot be undone."

/** What stands always in the same words, those of the page from requests.rs among them. */
internal val FIXED =
    mapOf(
        SECRET_QUESTION to R.string.send_secret,
        OWN_SITE_QUESTION to R.string.own_browser_site,
        OWN_TAB_QUESTION to R.string.own_browser_tab,
        "The page asks this, and the agent is about to agree." to R.string.page_asks,
        "The agent is about to send this from the tab that you shared." to R.string.page_is_shared,
        "The agent is about to pay in the tab that you shared." to R.string.page_is_shared_pays,
        "This card cannot show what is sent." to R.string.page_unread,
    )

/** Why something is asked. What an agent or a rule says for it stays as it is. */
fun Resources.why(request: Request): String? {
    val reason = request.reason
    FIXED[reason]?.let { return text(it) }
    val (before, after) = DELETION_QUESTION.split("{{days}}")
    val days = reason?.removeSurrounding(before, after)?.takeIf { it.toIntOrNull() != null } ?: return reason
    return text(Say(DELETION_QUESTION, mapOf("days" to days)))
}

val Asks.icon: ImageVector
    get() =
        when (this) {
            is Asks.Leave -> {
                when (Action.of(tool)) {
                    Action.Command -> Icons.Terminal

                    Action.Edit -> Icons.Pencil

                    Action.Network, Action.OwnBrowser,
                    Action.PageSend, Action.PageUpload, Action.PagePay, Action.PageScript, Action.PageAnswer,
                    -> Icons.Globe

                    Action.Phone -> Icons.Phone

                    Action.Setup -> Icons.Sliders

                    null -> Icons.Plug
                }
            }

            is Asks.Questions -> {
                Icons.Question
            }

            is Asks.Command -> {
                Icons.Terminal
            }

            is Asks.AtTheComputer -> {
                Icons.Computer
            }
        }

/** A question that one tap answers: one alone, with few options of which one is picked. */
fun Asks.answeredByTap(): Boolean = this is Asks.Questions && questions.size == 1 && !questions[0].several && questions[0].options.size in 1..3

/** What can only be allowed at the computer. The core has a word for the one kind that a person would not understand by it. */
@Composable
@ReadOnlyComposable
fun Asks.AtTheComputer.about(): String = about(LocalResources.current)

fun Asks.AtTheComputer.about(resources: Resources): String = when (what) {
    Handing.Secret -> resources.text(R.string.enter_secret)
    Handing.Takeover -> resources.text(R.string.takeover)
    Handing.Other -> if (word == "computer") resources.text(R.string.use_of_computer) else word
}

/** The command, the file or the address that a request is about. [onLaidOut] is told whether all of it can be read. */
@Composable
fun Target(target: String, lines: Int, modifier: Modifier = Modifier, change: Change? = null, onLaidOut: (whole: Boolean) -> Unit = {}) {
    val shown = remember(target) { withoutDisguise(target) }
    Box(modifier.fillMaxWidth().clip(InnerShape).background(Coy.colors.layer1).padding(horizontal = 12.dp, vertical = 9.dp)) {
        Column {
            Text(shown, style = Type.code, maxLines = lines, overflow = TextOverflow.Ellipsis, onTextLayout = { onLaidOut(!it.hasVisualOverflow) })
            if (change != null && change.added + change.removed > 0) Extent(change)
        }
    }
}

/** What a command asks, under the last line that it wrote before. [onLaidOut] is told whether all of the question can be read. */
@Composable
fun Asked(asks: Asks.Command, lines: Int, modifier: Modifier = Modifier, onLaidOut: (whole: Boolean) -> Unit = {}) {
    val (command, before, question) =
        remember(asks) { Triple(withoutDisguise(asks.said ?: asks.command), asks.before.lastOrNull()?.let(::withoutDisguise), withoutDisguise(asks.question)) }
    Column(modifier.fillMaxWidth().clip(InnerShape).background(Coy.colors.layer1).padding(horizontal = 12.dp, vertical = 9.dp)) {
        Text(command, color = Coy.colors.muted, style = if (asks.said == null) Type.code else Type.meta, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (before != null) Text(before, color = Coy.colors.muted, style = Type.code, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(question, style = Type.code, maxLines = lines, overflow = TextOverflow.Ellipsis, onTextLayout = { onLaidOut(!it.hasVisualOverflow) })
    }
}

/** How much an edit changes: whether it is a line or half of the file. What it changes stands on the page of the request. */
@Composable
fun Extent(change: Change) {
    val colors = Coy.colors
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        val more = if (change.cut) "…" else ""
        if (change.added > 0) Text("+${change.added}$more", color = colors.success, style = Type.code)
        if (change.removed > 0) Text("\u2212${change.removed}$more", color = colors.danger, style = Type.code)
    }
}

/**
 * A command as it is, with the characters named that nobody sees: some turn the direction of what follows them, and it would read as another
 * command than the one that runs.
 */
internal fun withoutDisguise(text: String): String = buildString {
    text.codePoints().forEach { character ->
        val hidden = Character.getType(character).toByte() in HIDDEN && character != '\n'.code && character != '\t'.code
        if (hidden) append("\\u{%x}".format(character)) else appendCodePoint(character)
    }
}

private val HIDDEN = setOf(Character.CONTROL, Character.FORMAT, Character.LINE_SEPARATOR, Character.PARAGRAPH_SEPARATOR)

/**
 * The part of a card that takes the person's decision on a request, and what has become of it.
 *
 * [legible]: whether what it would do can be read from its beginning to its end right here, as the layout says; null until it has said so.
 * Nobody allows here what is cut: then the page that shows all of it stands in the place of the allowance.
 */
@Composable
fun Deciding(
    request: Request,
    fate: Fate?,
    computer: Computer?,
    legible: Boolean?,
    onDecide: (Decision) -> Unit,
    onWhole: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val touch = LocalHapticFeedback.current
    val decide = { decision: Decision ->
        touch.performHapticFeedback(if (decision is Decision.Deny) HapticFeedbackType.Reject else HapticFeedbackType.Confirm)
        onDecide(decision)
    }
    Column(modifier, Arrangement.spacedBy(8.dp)) {
        if (fate != null && fate != Fate.Failed) {
            FateLine(fate, there = computer?.there == true)
            return@Column
        }
        if (fate == Fate.Failed) Text(text(R.string.decision_failed), color = Coy.colors.danger, style = Type.meta)
        when (val asks = request.asks) {
            is Asks.Leave -> {
                Choices {
                    Act(text(R.string.deny), { decide(Decision.Deny()) })
                    if (legible == false) {
                        Act(text(R.string.request_whole), onWhole, look = Look.Tinted)
                    } else {
                        Act(text(R.string.allow), { if (legible == true) decide(Decision.Allow) }, look = Look.Tinted)
                    }
                }
            }

            is Asks.AtTheComputer -> {
                Text(text(R.string.at_the_computer, computer?.name.orEmpty()), color = Coy.colors.muted, style = Type.meta)
                Act(text(R.string.deny), { decide(Decision.Deny()) }, Modifier.fillMaxWidth())
            }

            is Asks.Questions -> {
                if (asks.answeredByTap()) {
                    val question = asks.questions[0]
                    question.options.forEachIndexed { place, option ->
                        OptionRow(option.label, recommended = place == question.recommended) {
                            decide(Decision.Answers(listOf(Given(listOf(option.label), null))))
                        }
                    }
                } else {
                    Act(text(R.string.answer), onWhole, Modifier.fillMaxWidth(), Look.Tinted)
                }
            }

            is Asks.Command -> {
                val (yes, no) = asks.yes to asks.no
                // What may be no question has no answer in its card.
                if (legible == false || !asks.takesAnswer || !asks.sure) {
                    Act(text(R.string.request_whole), onWhole, Modifier.fillMaxWidth(), Look.Tinted)
                } else if (asks.written) {
                    Act(text(R.string.answer), onWhole, Modifier.fillMaxWidth(), Look.Tinted)
                } else if (yes != null && no != null) {
                    Choices {
                        Act(text(R.string.no), { decide(Decision.Typed(no)) })
                        Act(text(R.string.yes), { if (legible == true) decide(Decision.Typed(yes)) }, look = Look.Tinted)
                    }
                } else {
                    Act(text(R.string.go_on), { if (legible == true) decide(Decision.Typed("")) }, Modifier.fillMaxWidth(), Look.Tinted)
                }
            }
        }
    }
}

/** An option that is the answer as soon as it is tapped. */
@Composable
private fun OptionRow(label: String, recommended: Boolean, onClick: () -> Unit) {
    val colors = Coy.colors
    Pressable(onClick, Modifier.fillMaxWidth(), shape = InnerShape, plate = if (recommended) colors.accentPlate else colors.plate) {
        Row(
            Modifier.heightIn(min = TouchSize).padding(horizontal = 14.dp, vertical = 10.dp),
            Arrangement.spacedBy(10.dp),
            Alignment.CenterVertically,
        ) {
            val ink = if (recommended) colors.accent else colors.text
            Column(Modifier.weight(1f)) {
                Text(label, color = ink, style = Type.button)
                if (recommended && largeText) Text(text(R.string.recommended), color = ink, style = Type.meta)
            }
            if (recommended && !largeText) Text(text(R.string.recommended), color = ink, style = Type.meta)
        }
    }
}

/** What has become of a decision: it cannot be made a second time, so this stands in place of the buttons. */
@Composable
fun FateLine(fate: Fate, there: Boolean, modifier: Modifier = Modifier, whole: Boolean = false) {
    val colors = Coy.colors
    val said =
        when (fate) {
            is Fate.Going -> fate.decision.said()
            is Fate.Taken -> fate.decision.said()
            Fate.TooLate -> R.string.request_over
            Fate.Failed -> R.string.decision_failed
        }
    Box(modifier.heightIn(min = TouchSize).semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite }, Alignment.CenterStart) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            BesideLine(Type.button) {
                when {
                    fate is Fate.Going && !there -> Glyph(Icons.Clock, size = 18.dp, tint = colors.muted)
                    fate is Fate.Going -> WorkingMark(size = 15.dp, color = colors.muted)
                    fate is Fate.Taken -> Glyph(Icons.Check, size = 18.dp, tint = colors.success)
                    else -> Glyph(Icons.Clock, size = 18.dp, tint = colors.muted)
                }
            }
            Column {
                Text(text(said), style = Type.button)
                if (fate is Fate.Going && !there) Text(text(R.string.decision_waits), color = colors.muted, style = Type.meta)
                if (fate == Fate.TooLate && whole) Text(text(R.string.request_over_why), color = colors.muted, style = Type.body)
            }
        }
    }
}

private fun Decision.said(): Int = when (this) {
    Decision.Allow, Decision.AllowLasting, is Decision.AllowBy -> R.string.allowed
    is Decision.Deny -> R.string.denied
    is Decision.Answers, is Decision.Typed -> R.string.answered
    Decision.Dismiss -> R.string.dismissed
    Decision.Stop -> R.string.interrupted
    Decision.RunAgain -> R.string.run_again
}
