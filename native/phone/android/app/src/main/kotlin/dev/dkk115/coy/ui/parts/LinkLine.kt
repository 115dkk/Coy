package dev.dkk115.coy.ui.parts

import android.content.res.Resources
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Computer
import dev.dkk115.coy.model.End
import dev.dkk115.coy.model.From
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.Trouble
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.ago
import dev.dkk115.coy.words.text

/** How a computer stands that is not simply there. */
data class LinkWords(
    val what: String,
    /** What the person can do, or why it is so. */
    val how: String? = null,
    /** It is being tried right now, and may be there in a moment. */
    val trying: Boolean = false,
    /** It is worth to try once more. */
    val again: Boolean = false,
    /** When it was last there, where that helps. */
    val last: String? = null,
)

/** From this many failed tries on nobody is to wait for the next one: the person is told what to look at. */
private const val TRIES_ENOUGH = 2

/** Where the phone is while a computer is there: whoever has let it in from elsewhere sees that this works. */
val From.words: Int
    get() =
        when (this) {
            From.Home -> R.string.connected
            From.Outside -> R.string.connected_outside
            From.Vpn -> R.string.connected_vpn
            From.Cable -> R.string.connected_cable
            From.Hotspot -> R.string.connected_hotspot
        }

/** The words for how [computer] stands; null while it is there. */
fun Resources.linkWords(computer: Computer, now: Long): LinkWords? {
    val name = computer.name
    val last = computer.lastThere?.let { text(R.string.last_connected, ago(it, now)) }

    fun trying(tries: Int, trouble: Trouble?, words: Int): LinkWords = when {
        trouble == Trouble.NoNetwork -> LinkWords(text(R.string.no_network), last = last)
        trouble == Trouble.LocalNetwork -> LinkWords(text(R.string.local_network_off))
        trouble == Trouble.Key -> LinkWords(text(R.string.phone_key), text(R.string.phone_key_why))
        tries >= TRIES_ENOUGH -> LinkWords(text(R.string.connection_failed, name), text(R.string.unreachable_why), last = last)
        else -> LinkWords(text(words), trying = true)
    }
    return when (val link = computer.link) {
        is Link.Online -> {
            null
        }

        is Link.Connecting -> {
            trying(link.tries, link.trouble, R.string.connecting)
        }

        is Link.Reconnecting -> {
            trying(link.tries, link.trouble, R.string.reconnecting)
        }

        is Link.Ended -> {
            when (val why = link.why) {
                End.Removed -> {
                    LinkWords(text(R.string.computer_removed_phone, name), text(R.string.computer_removed_phone_why))
                }

                End.AppTooOld -> {
                    LinkWords(text(R.string.app_must_update), text(R.string.app_must_update_why, name))
                }

                is End.ComputerTooOld -> {
                    LinkWords(text(R.string.computer_must_update, name), text(R.string.computer_must_update_why, why.version), again = true)
                }

                is End.OtherVersion -> {
                    LinkWords(text(R.string.other_version, name), text(R.string.other_version_why, why.computer, why.app), again = true)
                }

                End.KeyGone -> {
                    LinkWords(text(R.string.must_connect_anew), text(R.string.key_gone_why))
                }

                End.KeyBusy -> {
                    LinkWords(text(R.string.phone_key), text(R.string.phone_key_why), again = true)
                }

                End.Closed, End.Failed -> {
                    LinkWords(text(R.string.connection_failed, name), text(R.string.connection_failed_why), again = true, last = last)
                }
            }
        }
    }
}

/** What the person can do about a computer that cannot be reached. */
@Composable
fun LinkAdvice(computer: Computer, modifier: Modifier = Modifier) {
    val resources = LocalResources.current
    val how = remember(computer, resources) { resources.linkWords(computer, 0)?.how } ?: return
    Text(how, modifier, color = Coy.colors.muted, style = Type.meta.breaking)
}

/** How a computer stands, on a line under a title. Nothing while it is there. */
@Composable
fun LinkLine(computer: Computer, modifier: Modifier = Modifier, lines: Int = Int.MAX_VALUE) {
    val resources = LocalResources.current
    if (computer.there) return
    val now = rememberNow(everyMs = 10_000)
    val words = remember(computer.name, computer.link, computer.lastThere, now, resources) { resources.linkWords(computer, now) } ?: return
    val colors = Coy.colors
    Row(modifier.semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite }, Arrangement.spacedBy(6.dp)) {
        BesideLine(Type.meta) {
            if (words.trying) WorkingMark(size = 13.dp, color = colors.muted) else Glyph(Icons.Alert, size = 15.dp, tint = colors.warning)
        }
        Facts(facts(words.what, words.last), color = if (words.trying) colors.muted else colors.warning, style = Type.meta.breaking, lines = lines)
    }
}
