package dev.dkk115.coy.ui

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Text
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.height
import dev.dkk115.coy.ui.parts.Facts
import dev.dkk115.coy.ui.parts.FactsAndText
import dev.dkk115.coy.ui.parts.facts
import dev.dkk115.coy.ui.parts.fit
import dev.dkk115.coy.ui.parts.lowered
import dev.dkk115.coy.ui.theme.Type
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Several facts in a line, by the rules of the desktop's `widgets/facts.rs`. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], qualifiers = "en-rUS-w360dp-h640dp-xhdpi")
class FactsTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    /** Each by how wide it is, and those that are cut before another goes. */
    private fun fits(room: Int, vararg wide: Int, cut: Set<Int> = emptySet()) = fit(wide.toList(), wide.indices.map { it in cut }, room, 12, 48)

    @Test
    fun `a long fact is cut before a short one goes`() {
        val place = intArrayOf(50, 300, 60)
        assertEquals(listOf(50, 300, 60), fits(434, *place, cut = setOf(1)))
        assertEquals("the last one is still there", listOf(50, 100, 60), fits(234, *place, cut = setOf(1)))
        assertEquals("of the long one more than its first letters stays", listOf(50, 88), fits(150, *place, cut = setOf(1)))
        assertEquals(listOf(50), fits(100, *place, cut = setOf(1)))
        assertEquals("the first one stays", listOf(30), fits(30, *place, cut = setOf(1)))
    }

    @Test
    fun `whole facts go from the end`() {
        assertEquals(listOf(listOf(40, 40, 40), listOf(40, 40), listOf(40)), listOf(144, 143, 91).map { fits(it, 40, 40, 40) })
    }

    @Test
    fun `two long facts share what there is`() {
        assertEquals(listOf(100, 100), fits(212, 300, 200, cut = setOf(0, 1)))
        assertEquals("one that is nearly whole is whole", listOf(140, 60), fits(212, 300, 60, cut = setOf(0, 1)))
    }

    @Test
    fun `where there are too few lines a long one is cut, and then whole ones go`() {
        assertEquals("they all stay", listOf(1, 3, 1), lowered(listOf(1, 3, 1), Int.MAX_VALUE))
        assertEquals("the short one behind it is there", listOf(2, 1), lowered(listOf(4, 1), 3))
        assertEquals("nobody would read the beginnings of two long ones", listOf(2, 0), lowered(listOf(3, 2), 2))
        assertEquals("the last one is cut when those before it are whole", listOf(1, 1), lowered(listOf(1, 2), 2))
        assertEquals("the end goes", listOf(1, 1, 0), lowered(listOf(5, 1, 1), 2))
        assertEquals(listOf(1, 1, 0), lowered(listOf(1, 1, 1), 2))
    }

    @Test
    fun `a line is as high as a text, and is heard as one phrase`() {
        val said = facts("Waiting for approval", null, "1m 05s", "", "Office", "a-folder-with-a-long-name")
        rule.setContent {
            Column(Modifier.width(200.dp)) {
                Text("One", Modifier.testTag("text"), style = Type.body)
                Facts(said, Modifier.testTag("one"), style = Type.body, lines = 1)
                Facts(said, Modifier.testTag("two"), style = Type.body, lines = 2)
                Facts(said, Modifier.testTag("all"), style = Type.body)
                FactsAndText(
                    facts("shop-api"),
                    "The import takes 3.2 seconds now, and it took 40 before that.",
                    Modifier.testTag("said"),
                    style = Type.body,
                    lines = 2,
                )
            }
        }
        val high = { tag: String -> rule.onNodeWithTag(tag).getBoundsInRoot().height.value }
        assertEquals(listOf(1f, 2f, 3f, 2f), listOf("one", "two", "all", "said").map { high(it) / high("text") })
        assertEquals(3, rule.onAllNodesWithText("Waiting for approval, 1m 05s, Office, a-folder-with-a-long-name").fetchSemanticsNodes().size)
        rule.onNodeWithText("shop-api, The import takes 3.2 seconds now, and it took 40 before that.").assertExists()
    }

    @Test
    fun `one that has no room in any line begins behind the others`() {
        val (size, state) = "48 MB" to "Will go on when the computer is connected again"
        rule.setContent {
            Column(Modifier.width(140.dp)) {
                Text("$size, $state", Modifier.testTag("text"), style = Type.body)
                Facts(facts(size, state), Modifier.testTag("facts"), style = Type.body)
                Text(state, Modifier.testTag("state"), style = Type.body)
            }
        }
        val high = { tag: String -> rule.onNodeWithTag(tag).getBoundsInRoot().height }
        assertEquals("no line more than a text has", high("text"), high("facts"))
        assertTrue("it is longer than a line", high("state") > 40.dp)
    }
}
