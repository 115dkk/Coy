package dev.dkk115.coy.ui.parts

import android.os.SystemClock
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot

/**
 * Whether a touch can have been meant for what lies under it. Something that has just come or moved lies where something else was a moment
 * ago, and the finger was on its way to that.
 */
class Calm(private val now: () -> Long = SystemClock::uptimeMillis) {
    private var place: Float? = null
    private var movedAt = Long.MIN_VALUE

    /** It lies at [top] now. [byHand]: the person has moved it there and knows where it is. */
    fun lies(top: Float, byHand: Boolean) {
        val before = place
        place = top
        if (before != top && !byHand) movedAt = now()
    }

    private var said: Any? = null

    /** It says [what] now, in the same place. */
    fun says(what: Any) {
        if (said != null && said != what) movedAt = now()
        said = what
    }

    fun takes(): Boolean = movedAt == Long.MIN_VALUE || now() - movedAt >= SETTLED_MS

    companion object {
        const val SETTLED_MS = 400L
    }
}

/**
 * Takes no touch for [Calm.SETTLED_MS] after this has appeared or was moved by something other than the person's own scrolling of [list], and
 * drops one that was under way when it moved. A screen reader's activation is no touch: it names what it activates.
 */
@Composable
fun Modifier.calmTaps(list: LazyListState? = null, calm: Calm = remember { Calm() }): Modifier = this
    .onGloballyPositioned { calm.lies(it.positionInRoot().y, byHand = list?.isScrollInProgress == true) }
    .only(calm)

/** The same for something that stays where it is and is about something else from one moment to the next: [what] it is about. */
@Composable
fun Modifier.calmAbout(what: Any): Modifier {
    val calm = remember { Calm() }
    SideEffect { calm.says(what) }
    return only(calm)
}

private fun Modifier.only(calm: Calm): Modifier = this
    .pointerInput(calm) {
        awaitPointerEventScope {
            var refused = false
            while (true) {
                val event = awaitPointerEvent(PointerEventPass.Initial)
                if (event.type == PointerEventType.Press) refused = false
                if (!calm.takes()) refused = true
                // Taken away before the buttons inside see it: for them there was no touch.
                if (refused) event.changes.forEach { if (it.pressed != it.previousPressed) it.consume() }
            }
        }
    }
