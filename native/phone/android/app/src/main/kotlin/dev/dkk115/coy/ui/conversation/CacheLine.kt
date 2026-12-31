package dev.dkk115.coy.ui.conversation

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.text
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Cache
import dev.dkk115.coy.model.CacheNow
import dev.dkk115.coy.model.Reading
import dev.dkk115.coy.model.cacheNow
import dev.dkk115.coy.model.changesIn
import dev.dkk115.coy.store.Outgoing
import dev.dkk115.coy.ui.parts.Act
import dev.dkk115.coy.ui.parts.Facts
import dev.dkk115.coy.ui.parts.Glyph
import dev.dkk115.coy.ui.parts.Icons
import dev.dkk115.coy.ui.parts.InnerShape
import dev.dkk115.coy.ui.parts.LocalClock
import dev.dkk115.coy.ui.parts.Pressable
import dev.dkk115.coy.ui.parts.TouchSize
import dev.dkk115.coy.ui.parts.breaking
import dev.dkk115.coy.ui.parts.facts
import dev.dkk115.coy.ui.parts.withText
import dev.dkk115.coy.ui.theme.Coy
import dev.dkk115.coy.ui.theme.Type
import dev.dkk115.coy.words.cacheGone
import dev.dkk115.coy.words.cacheSaid
import dev.dkk115.coy.words.listed
import dev.dkk115.coy.words.running
import dev.dkk115.coy.words.text
import kotlinx.coroutines.delay

// The prompt cache of a conversation (docs/adr/0026): how long the provider still holds it, in the sheet about the context, and one line over
// the field once it is gone. The computer says when that changes and never how time passes, so the time is counted here.

/**
 * The time, told again when that changes something: [next] says in how many milliseconds, and null when it does no more. Also when the
 * person comes back to the app, for a phone that slept has counted nothing meanwhile.
 */
@Composable
private fun rememberTime(cache: Cache, next: (now: Long) -> Long?): Long {
    val clock = LocalClock.current
    var now by remember(cache, clock) { mutableLongStateOf(clock()) }
    var back by remember { mutableIntStateOf(0) }
    LifecycleEventEffect(Lifecycle.Event.ON_START) { back++ }
    LaunchedEffect(cache, clock, back) {
        while (true) {
            now = clock()
            delay(next(now) ?: break)
        }
    }
    return now
}

/** In the sheet: what is left of it or since when it is gone, what Coy does before the end, and what the next message meets after it. */
@Composable
internal fun CacheDetail(cache: Cache, unkept: Boolean = false, onAct: (Cache.Act) -> Unit = {}) {
    val colors = Coy.colors
    val resources = LocalResources.current
    val now = rememberTime(cache) { changesIn(cache, it) }
    val said = remember(cache, now, resources) { resources.cacheSaid(cache, now) }
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(3.dp)) {
        Column(Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}, Arrangement.spacedBy(3.dp)) {
            // A day and a time that have no room beside the word, as in a large text, stand below it.
            FlowRow(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, itemVerticalAlignment = Alignment.CenterVertically) {
                Text(text(R.string.cache), Modifier.padding(end = 12.dp), style = Type.entry)
                // Seconds that go by do not move what stands before them.
                said.beside?.let { Text(it, color = colors.muted, style = Type.body.breaking.copy(fontFeatureSettings = "tnum")) }
            }
            Facts(facts(*said.left.toTypedArray()), color = colors.muted, style = Type.body)
            if (said.below.isNotEmpty()) Text(resources.running(said.below), color = colors.muted, style = Type.body.breaking)
            if (unkept) Text(text(R.string.cache_unkept), color = colors.warning, style = Type.body.breaking)
        }
        cache.act?.takeIf { cacheNow(cache, now) is CacheNow.Live }?.let { act ->
            Act(text(act.words(cache.keeps)), { onAct(act) }, Modifier.fillMaxWidth().padding(top = 9.dp))
        }
    }
}

private fun Cache.Act.words(keeps: Cache.Keeps?): Int {
    val work = keeps?.work ?: Cache.Work.Refresh
    return when (this) {
        Cache.Act.Stop -> {
            when (work) {
                Cache.Work.Refresh -> R.string.cache_refresh_stop
                Cache.Work.Compact -> R.string.cache_compact_cancel
                Cache.Work.Tidy -> R.string.cache_tidy_cancel
            }
        }

        Cache.Act.Resume -> {
            if (work == Cache.Work.Refresh) R.string.cache_refresh_again else R.string.cache_schedule_again
        }
    }
}

/**
 * The cache that a line over the field can be about. There is none while a turn runs or a message is on its way, nor where something else is
 * to be read or to be decided there first. A conversation that is only being opened, or whose computer is away, was told of long ago: Coy may
 * have refreshed the cache since.
 */
internal val Talk.cacheToTell: Cache?
    get() {
        val about = conversation?.takeIf { it.state == Reading.Open }?.about ?: return null
        val quiet =
            asks.isEmpty() && hooks == null && !usage.compacting && about.waiting.isEmpty() && outgoing.all { it.state == Outgoing.State.Refused }
        // Where the computer goes on by itself nobody is about to write, and the line that says so stands there.
        return about.cache?.takeIf { it.again != null && rests && quiet && about.goesOnAt == null && trouble == null && !returnsTell(undo, returns) }
    }

/** What the line says of [cache], from the moment on when it is gone; null before. */
@Composable
internal fun rememberCacheGone(cache: Cache?): List<String>? {
    if (cache == null) return null
    val resources = LocalResources.current
    val now = rememberTime(cache) { now -> cache.toldFrom?.let { it - now }?.takeIf { it > 0 } }
    return remember(cache, now, resources) { resources.cacheGone(cache, now) }
}

/**
 * That the cache is gone, and what the next message meets. It is no warning, for nothing is wrong: it stands where the line is that says
 * what the agent does while a turn runs, in the same ink, and is as high with two lines of text as with one. A large text may take three.
 */
@Composable
internal fun CacheLine(said: List<String>, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val colors = Coy.colors
    val phrase = LocalResources.current.listed(said)
    Pressable(onClick, modifier.fillMaxWidth().semantics { role = Role.Button }, InnerShape, says = text(R.string.show_more)) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = TouchSize).padding(horizontal = 10.dp),
            Arrangement.spacedBy(8.dp),
            Alignment.CenterVertically,
        ) {
            Glyph(Icons.Clock, size = 16.dp, tint = colors.muted)
            // What follows stands beside the first words where all of it has room there, and below them otherwise.
            FlowRow(
                Modifier.weight(1f).clearAndSetSemantics { text = AnnotatedString(phrase) },
                Arrangement.spacedBy(12.dp.withText()),
                itemVerticalAlignment = Alignment.CenterVertically,
            ) {
                said.forEach { Text(it, color = colors.muted, style = Type.meta.breaking) }
            }
            Glyph(Icons.Unfold, Modifier.rotate(180f), 17.dp, colors.muted)
        }
    }
}
