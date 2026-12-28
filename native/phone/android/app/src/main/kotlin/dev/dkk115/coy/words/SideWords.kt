package dev.dkk115.coy.words

import android.content.res.Resources
import dev.dkk115.coy.R
import dev.dkk115.coy.model.SideTrouble
import dev.dkk115.coy.model.SideWhy

// What the side chat says of what went wrong, by the cases of the desktop (`side_chat/words.rs`). Where that speaks of the program that the
// person sits at, or of a session, the phone has words of its own.

/** What was asked of the computer. */
enum class SideAsked {
    /** To answer a question, which is back in the field. */
    Question,

    /** What there is. */
    Reading,

    /** To stop, or to clear. */
    Change,

    /** The question was taken, and its answer has failed. */
    Answer,
}

/** [detail]: in the words of the core or the provider, where the sentence says no more than that it failed. */
data class SideSaid(val what: String, val detail: String?)

/** So much of a provider's own words is shown. */
private const val DETAIL = 600

fun Resources.sideSaid(trouble: SideTrouble, asked: SideAsked): SideSaid = SideSaid(text(wordsOf(trouble.why, asked)), trouble.detail?.take(DETAIL))

internal fun wordsOf(why: SideWhy, asked: SideAsked): Int = when (why) {
    SideWhy.NoConversation -> {
        R.string.conversation_gone
    }

    SideWhy.NoModel -> {
        R.string.side_no_model
    }

    SideWhy.Busy -> {
        R.string.side_busy
    }

    SideWhy.TooLong -> {
        R.string.side_too_long
    }

    SideWhy.OtherVersion -> {
        R.string.side_newer
    }

    SideWhy.CutOff -> {
        R.string.side_cut_off
    }

    SideWhy.NoWords -> {
        R.string.side_no_words
    }

    SideWhy.Unreachable -> {
        if (asked == SideAsked.Question) R.string.side_lost else R.string.not_connected
    }

    SideWhy.Other -> {
        when (asked) {
            SideAsked.Question -> R.string.side_not_sent
            SideAsked.Reading -> R.string.side_not_read
            SideAsked.Change -> R.string.side_not_changed
            SideAsked.Answer -> R.string.side_not_answered
        }
    }
}
