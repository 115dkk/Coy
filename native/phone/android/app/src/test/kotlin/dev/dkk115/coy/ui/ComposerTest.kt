package dev.dkk115.coy.ui

import android.app.Application
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.net.Uri
import android.os.Looper
import android.view.View
import android.view.WindowInsetsAnimation
import android.view.animation.PathInterpolator
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import androidx.activity.ComponentActivity
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsNotFocused
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.inputmethod.EditorInfoCompat
import androidx.core.view.inputmethod.InputConnectionCompat
import androidx.core.view.inputmethod.InputContentInfoCompat
import com.github.takahirom.roborazzi.ExperimentalRoborazziApi
import com.github.takahirom.roborazzi.captureScreenRoboImage
import dev.dkk115.coy.model.PieceState
import dev.dkk115.coy.store.Inside
import dev.dkk115.coy.ui.conversation.Adding
import dev.dkk115.coy.ui.conversation.Composer
import dev.dkk115.coy.ui.conversation.FieldFiles
import dev.dkk115.coy.ui.conversation.Keys
import dev.dkk115.coy.ui.conversation.ShownPiece
import dev.dkk115.coy.ui.home.HomeActions
import dev.dkk115.coy.ui.home.HomeScreen
import dev.dkk115.coy.ui.parts.LocalClock
import dev.dkk115.coy.ui.theme.CoyTheme
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.io.File
import kotlin.math.abs

/** The keyboard comes, so high, or goes, at once. */
internal fun ComponentActivity.keyboard(high: Int) {
    val told = WindowInsetsCompat.Builder().setInsets(WindowInsetsCompat.Type.ime(), Insets.of(0, 0, 0, high)).build()
    ViewCompat.dispatchApplyWindowInsets(window.decorView, told)
}

/** What a keyboard gets from the field that has the focus. */
internal fun ComponentActivity.input(): Pair<EditorInfo, InputConnection> {
    val info = EditorInfo()
    val view = checkNotNull(window.decorView.findFocus()) { "nothing has the focus" }
    return info to checkNotNull(view.onCreateInputConnection(info)) { "it takes no text" }
}

/** Hands a picture over as a keyboard does. */
internal fun Pair<EditorInfo, InputConnection>.commit(at: Uri, kind: String = "image/png"): Boolean =
    InputConnectionCompat.commitContent(second, first, InputContentInfoCompat(at, ClipDescription("clip", arrayOf(kind)), null), 0, null)

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h640dp-xhdpi", application = Application::class)
class ComposerTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private val field = TextFieldState()
    private val keys = Keys()
    private val taken = ArrayList<Pair<List<Uri>, List<Uri>>>()
    private val adding = Adding(receive = { pictures, files -> taken += pictures to files })
    private var pieces by mutableStateOf(emptyList<ShownPiece>())
    private var covered by mutableStateOf(false)

    private fun open() {
        // As the app is, or the window keeps the keyboard's room for itself.
        rule.runOnUiThread { rule.activity.enableEdgeToEdge() }
        rule.setContent {
            CoyTheme {
                Box(Modifier.fillMaxSize(), Alignment.BottomCenter) {
                    Composer(field, "Message", FieldFiles(pieces, true, "", {}, null, adding), {}, keys = keys, covered = covered)
                }
            }
        }
        settle()
    }

    private fun settle() = repeat(3) {
        shadowOf(Looper.getMainLooper()).idle()
        rule.waitForIdle()
        rule.mainClock.advanceTimeBy(300)
    }

    private fun set(what: () -> Unit) {
        rule.runOnUiThread(what)
        settle()
    }

    private val text get() = rule.onNode(hasSetTextAction())

    private fun begin(): Pair<EditorInfo, InputConnection> {
        open()
        text.performClick()
        settle()
        return rule.runOnUiThread<Pair<EditorInfo, InputConnection>> { rule.activity.input() }
    }

    private fun paste(clip: ClipData) {
        set { rule.activity.getSystemService(ClipboardManager::class.java).setPrimaryClip(clip) }
        text.performSemanticsAction(SemanticsActions.PasteText)
        settle()
    }

    private fun at(name: String, host: String = "keyboard") = Uri.parse("content://$host/$name")

    @Test
    fun `a keyboard is told of pictures by name and first, and hands them over`() {
        val input = begin()
        // Samsung's reads no picture out of the general kind where that comes first.
        val kinds = EditorInfoCompat.getContentMimeTypes(input.first).toList()
        assertEquals("image/*", kinds.first())
        assertTrue("$kinds", kinds.containsAll(listOf("image/png", "image/jpeg", "image/gif", "image/webp")) && kinds.last() == "*/*")
        rule.runOnUiThread {
            assertTrue(input.commit(at("1.png")))
            input.second.commitText("Look", 1)
            assertTrue("one that is no picture goes as a file", input.commit(at("2.pdf"), "application/pdf"))
        }
        settle()
        assertEquals(listOf(listOf(at("1.png")) to emptyList(), emptyList<Uri>() to listOf(at("2.pdf"))), taken)
        assertEquals("what is typed goes on into the field", "Look", field.text.toString())
    }

    @Test
    fun `a file of this app's own is not taken from another one`() {
        val input = begin()
        rule.runOnUiThread { input.commit(Uri.parse("content://${rule.activity.packageName}.taken/taken/a.jpg")) }
        paste(ClipData(ClipDescription("clip", arrayOf("image/png")), ClipData.Item(Uri.parse("file:///data/data/${rule.activity.packageName}/key.png"))))
        assertTrue("$taken", taken.isEmpty())
    }

    @Test
    fun `a picture is pasted to the message, and a text into it`() {
        begin()
        paste(ClipData(ClipDescription("clip", arrayOf("image/jpeg")), ClipData.Item(at("3.jpg", "clipboard"))))
        assertEquals(listOf(at("3.jpg", "clipboard")), taken.single().first)
        paste(ClipData.newPlainText("clip", "Hello"))
        // A text that brings its address along, as a contact does, is what was copied.
        paste(ClipData(ClipDescription("clip", arrayOf("text/plain")), ClipData.Item(" there", null, at("4"))))
        assertEquals("Hello there", field.text.toString())
        assertEquals(1, taken.size)
    }

    @Test
    fun `the arrow is off until there is something that can go`() {
        open()
        val arrow = rule.onNodeWithContentDescription("Send")
        arrow.assertIsNotEnabled()
        set { pieces = photos(Inside.State.TooLarge).map { ShownPiece(it, PieceState.There) } }
        arrow.assertIsNotEnabled()
        set { pieces = photos(Inside.State.TooLarge, Inside.State.Preparing).map { ShownPiece(it, PieceState.There) } }
        arrow.assertIsEnabled()
        // Each has a cross of its own that a finger finds.
        val crosses = rule.onAllNodesWithContentDescription("Take out of the message", substring = true).fetchSemanticsNodes()
        assertEquals(2, crosses.size)
        assertTrue(crosses.all { it.size.width >= 96 && it.size.height >= 96 && it.touchBoundsInRoot.width >= 96 })
        assertTrue("they do not lie over each other", crosses[0].boundsInRoot.right <= crosses[1].boundsInRoot.left)
    }

    @Test
    fun `the keyboard goes for what opens over the field and comes back, but only where it was`() {
        open()
        set { covered = true }
        set { covered = false }
        text.assertIsNotFocused()
        text.performClick()
        set { rule.activity.keyboard(520) }
        text.assertIsFocused()
        set { covered = true }
        text.assertIsNotFocused()
        set { rule.activity.keyboard(0) }
        text.assertIsNotFocused()
        set { covered = false }
        text.assertIsFocused()
        set { rule.activity.keyboard(520) }
        // Another keyboard takes the place of this one.
        rule.runOnUiThread { rule.activity.keyboard(0) }
        rule.mainClock.advanceTimeBy(200)
        set { rule.activity.keyboard(600) }
        text.assertIsFocused()
        // The way back puts it away.
        set { rule.activity.keyboard(0) }
        text.assertIsNotFocused()
    }
}

/** What moves when somebody begins to write a new task: one thing, once, and nothing within it. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "ko-rKR-w412dp-h915dp-night-xhdpi")
class ComposerMovesTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private val high = 640
    private val movement = WindowInsetsAnimation(WindowInsetsCompat.Type.ime(), PathInterpolator(0.2f, 0f, 0f, 1f), LASTS)
    private val decor: View get() = rule.activity.window.decorView
    private var pictures = 0

    private fun insets(now: Int) = WindowInsetsCompat
        .Builder()
        .setInsets(WindowInsetsCompat.Type.ime(), Insets.of(0, 0, 0, now))
        .setVisible(WindowInsetsCompat.Type.ime(), now > 0)
        .build()
        .toWindowInsets()!!

    /** How it stands in one frame. The chip is null while it is not there. */
    private data class Frame(val plus: Rect, val text: Rect, val arrow: Rect, val chip: Rect?, val keyboard: Int)

    private fun box(says: String) = rule
        .onAllNodesWithContentDescription(says, substring = true)
        .fetchSemanticsNodes()
        .firstOrNull()
        ?.boundsInRoot

    @OptIn(ExperimentalRoborazziApi::class)
    private fun frame(keyboard: Int): Frame {
        rule.mainClock.advanceTimeByFrame()
        // Every second one is enough for the eye.
        System.getProperty("coy.pictures")?.let { if (pictures++ % 2 == 0) captureScreenRoboImage(File(it, "moves-%02d.png".format(pictures)).path) }
        return Frame(box("메시지에 추가")!!, box("새 작업")!!, box("시작")!!, box("작업할 폴더"), keyboard)
    }

    /** The keyboard goes from one height to the other as the phone moves it, some time after it was asked for. */
    private fun moves(from: Int, to: Int, late: Int): List<Frame> {
        val before = List(late) { frame(from) }
        rule.runOnUiThread {
            decor.dispatchWindowInsetsAnimationPrepare(movement)
            decor.dispatchApplyWindowInsets(insets(to))
            decor.dispatchWindowInsetsAnimationStart(
                movement,
                WindowInsetsAnimation.Bounds(
                    android.graphics.Insets.NONE,
                    android.graphics.Insets.of(0, 0, 0, high),
                ),
            )
        }
        val steps = (LASTS / 16).toInt()
        val during =
            (1..steps).map { step ->
                movement.fraction = step / steps.toFloat()
                val now = from + ((to - from) * movement.interpolatedFraction).toInt()
                rule.runOnUiThread { decor.dispatchWindowInsetsAnimationProgress(insets(now), listOf(movement)) }
                frame(now)
            }
        rule.runOnUiThread { decor.dispatchWindowInsetsAnimationEnd(movement) }
        return before + during + List(20) { frame(to) }
    }

    @Test
    fun `the field rises with the keyboard and goes back with it, and nothing in it changes its place`() {
        val shown = Shown(korean = true)
        rule.setContent {
            CompositionLocalProvider(LocalClock provides { Shown.NOW }) {
                CoyTheme {
                    val home = remember { shown.calm() }
                    HomeScreen(home, taskOf(home), HomeActions())
                }
            }
        }
        rule.waitForIdle()
        rule.mainClock.autoAdvance = false
        val rest = frame(0)
        assertEquals("nothing is offered before", null, rest.chip)
        rule.onNode(hasSetTextAction()).performClick()
        val up = moves(0, high, late = 6)
        stands(listOf(rest) + up, rises = true)
        val open = up.last()
        assertTrue("${open.chip}", open.chip!!.top >= open.text.bottom && open.chip.height >= 96)
        // They come with it, and neither before nor after.
        val chips = up.map { frame -> frame.arrow.top + frame.keyboard - rest.arrow.top }
        up.zip(chips).forEach { (frame, by) -> assertTrue("$frame", abs(by / chips.last() - frame.keyboard / high.toFloat()) < 0.12f) }

        val down = moves(high, 0, late = 0)
        stands(listOf(open) + down, rises = false)
        assertEquals("it is as it was", rest, down.last())
    }

    private fun stands(frames: List<Frame>, rises: Boolean) {
        val first = frames.first()
        for (frame in frames) {
            assertEquals("the plus and the text", first.text.top - first.plus.top, frame.text.top - frame.plus.top, 0.5f)
            assertEquals("the arrow and the text", first.text.top - first.arrow.top, frame.text.top - frame.arrow.top, 0.5f)
            assertEquals(listOf(first.plus.left, first.text.left, first.arrow.left), listOf(frame.plus.left, frame.text.left, frame.arrow.left))
            assertEquals(first.text.size, frame.text.size)
        }
        frames.zipWithNext().forEach { (one, next) ->
            val by = next.arrow.top - one.arrow.top
            assertTrue("it turned back by $by", if (rises) by <= 0.5f else by >= -0.5f)
        }
    }

    private companion object {
        /** As long as Android's own keyboard takes. */
        const val LASTS = 285L
    }
}
