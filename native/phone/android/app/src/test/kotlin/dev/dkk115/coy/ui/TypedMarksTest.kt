package dev.dkk115.coy.ui

import dev.dkk115.coy.ui.conversation.typedMarks
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import java.io.File

@RunWith(RobolectricTestRunner::class)
class TypedMarksTest {
    @Test
    fun `the cases of the desktop`() {
        val cases = org.json.JSONArray(File("../../../desktop/crates/coy-presentation/tests/typed_marks.json").readText())
        for (at in 0 until cases.length()) {
            val case = cases.getJSONArray(at)
            val text = case.getString(0)
            val marks = case.getJSONArray(1)
            val expected = List(marks.length()) { mark -> List(4) { marks.getJSONArray(mark).getString(it) } }
            assertEquals(
                text,
                expected,
                typedMarks(text).map { listOf(it.kind.name, text.substring(it.open), text.substring(it.inside), text.substring(it.close)) },
            )
        }
    }

    @Test
    fun `the signs are in sight while the cursor is beside them`() {
        val text = "a **b** c"
        val mark = typedMarks(text).single()
        assertEquals((2..7).toList(), text.indices.filter { mark.showsSigns(it, it) })
    }
}
