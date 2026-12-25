package dev.dkk115.coy.model

import org.junit.Assert.assertEquals
import org.junit.Test

class ProgressTest {
    private fun step(words: String, state: Step.State = Step.State.Open) = Step(words, words, null, state)

    private fun group(name: String?, vararg steps: Step) = StepGroup(name?.let(StepGroup.Heading::Phase) ?: StepGroup.Heading.None, steps.toList())

    private fun progress(vararg left: StepGroup, done: List<Step> = emptyList(), dropped: List<Step> = emptyList()) =
        Progress(HowFar(done.size, 9), Progress.Pace.GoesOn, left.toList(), dropped, done)

    private fun List<StepGroup>.names() = map { group -> group.steps.joinToString(" ") { "${it.words}:${it.state}" } }

    @Test
    fun `whoever reads the list finds each step where it was, with another sign`() {
        val first = progress(group("One", step("b", Step.State.InHand), step("a")), group("Two", step("c")), done = listOf(step("z", Step.State.Done)))
        val shown = first.held(null)
        assertEquals(listOf("b:InHand a:Open", "c:Open"), shown.names())
        val next =
            progress(
                group("Two", step("c", Step.State.InHand), step("d")),
                group("Three", step("e")),
                done = listOf(step("z", Step.State.Done), step("b", Step.State.Done)),
                dropped = listOf(step("a", Step.State.Dropped)),
            ).held(shown)
        assertEquals("new ones come last, and nothing moves up", listOf("b:Done a:Dropped", "c:InHand d:Open", "e:Open"), next.names())
        val last = progress(done = listOf("z", "b", "c", "d").map { step(it, Step.State.Done) }).held(next)
        assertEquals("what the agent has taken off the list goes", listOf("b:Done", "c:Done d:Done"), last.names())
    }

    @Test
    fun `a list that is done when it is opened is shown and not folded`() {
        val done = listOf(step("a", Step.State.Done), step("b", Step.State.Done))
        assertEquals(listOf("a:Done b:Done"), progress(done = done).held(null).names())
        assertEquals(
            "one of dropped steps alone has them below",
            emptyList<String>(),
            progress(dropped = listOf(step("x", Step.State.Dropped))).held(null).names(),
        )
    }
}
