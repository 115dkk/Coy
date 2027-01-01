package dev.dkk115.coy.model

import dev.dkk115.coy.markdown.Block
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class ModelTest {
    private val ref = SessionRef("pc", "s")

    private fun session(id: String, at: Long, working: Boolean = false) = Session(SessionRef("pc", id), id, "", null, at, working, null)

    private fun request(id: String, session: String, at: Long) =
        Request(RequestRef("pc", id), SessionRef("pc", session), Asks.Leave("bash", "ls", null), null, null, at, null)

    private fun Home.names() = Triple(waiting.map { it.request.ref.id }, working.map { it.title }, recent.map { it.title })

    @Test
    fun `every session stands in one group, by what the person has to do with it`() {
        val computer =
            Computer(
                "pc",
                "PC",
                Link.Online("1"),
                sessions = listOf(session("old", 1), session("asks", 5, working = true), session("runs", 3, working = true), session("new", 9)),
                known = true,
                requests = listOf(request("second", "asks", 20), request("first", "asks", 10)),
            )
        val home = homeOf(listOf(computer), emptyMap(), emptyList())
        assertEquals(Triple(listOf("first", "second"), listOf("runs"), listOf("new", "old")), home.names())
        val answered = homeOf(listOf(computer), mapOf(RequestRef("pc", "first") to Fate.Taken(Decision.Allow)), emptyList())
        assertEquals("the other request keeps it waiting", Triple(listOf("second"), listOf("runs"), listOf("new", "old")), answered.names())
        val both = homeOf(listOf(computer), computer.requests.associate { it.ref to Fate.Taken(Decision.Allow) }, emptyList())
        assertEquals("with its answers it goes to those that work", Triple(emptyList<String>(), listOf("asks", "runs"), listOf("new", "old")), both.names())
    }

    @Test
    fun `nothing is asked for a computer that no answer reaches any more`() {
        val computer = Computer("pc", "PC", Link.Ended(End.Removed), sessions = listOf(session("asks", 5)), requests = listOf(request("r", "asks", 1)))
        assertEquals(Triple(emptyList<String>(), emptyList<String>(), listOf("asks")), homeOf(listOf(computer), emptyMap(), emptyList()).names())
    }

    @Test
    fun `several computers make one list, the newest first`() {
        fun computer(id: String, vararg at: Long) =
            Computer(id, id, sessions = at.map { Session(SessionRef(id, "$it"), "$id$it", "", null, it, false, null) }, known = true)
        assertEquals(listOf("b4", "a3", "b2", "a1"), homeOf(listOf(computer("a", 3, 1), computer("b", 4, 2)), emptyMap(), emptyList()).recent.map { it.title })
    }

    private fun tool(id: String, state: ToolState = ToolState.Done, agent: Agent? = null) =
        Row(id, null, Content.Tool("bash", "Ran 1 command", "ls", false, state, null, null, null, agent = agent))

    private fun talk(working: Boolean, vararg rows: Row) = Conversation(ref, rows.toList(), About("", working, null, emptyList(), null), Reading.Open)

    @Test
    fun `steps between two parts of an answer are one cell, and an agent has its own`() {
        val cells =
            Cells().of(
                talk(
                    false,
                    Row("u", null, Content.Person("Go")),
                    Row("t", null, Content.Thought("x", "x", false)),
                    tool("1"),
                    tool("2"),
                    Row("a", null, Content.Reply("One\n\nTwo")),
                    tool("3"),
                    tool("4", agent = Agent("Worker", null, null)),
                    tool("5"),
                    Row("b", null, Content.Reply("Three")),
                    Row("e", null, Content.TurnEnd(Ending.Done, 5, null, null, null)),
                ),
            )
        val kinds = cells.map { it::class.simpleName }
        assertEquals(listOf("Bubble", "Steps", "Prose", "Prose", "Steps", "Helper", "Steps", "Prose", "End"), kinds)
        assertEquals(2, (cells[1] as Cell.Steps).tools)
        with(cells.last() as Cell.End) {
            assertEquals("One\n\nTwo\n\nThree", reply)
            assertTrue(worked)
        }
        assertEquals("a list needs different keys", cells.size, cells.map { it.key }.toSet().size)
    }

    @Test
    fun `a message says who wrote it, and a run without news is a line of its own`() {
        val other = Sender.Session(SessionRef("pc", "notes"), "Notes")
        val cells =
            Cells().of(
                talk(
                    false,
                    Row("u", null, Content.Person("Look", from = Sender.Automation)),
                    Row("a", null, Content.NothingNew),
                    Row("e", null, Content.TurnEnd(Ending.Done, 5, null, null, null)),
                    Row("v", null, Content.Person("Check", from = other)),
                    Row("w", null, Content.Person("Go")),
                ),
            )
        assertEquals(listOf("Bubble", "NothingNew", "End", "Bubble", "Bubble"), cells.map { it::class.simpleName })
        assertEquals(listOf(Sender.Automation, other, null), cells.filterIsInstance<Cell.Bubble>().map { it.from })
        assertEquals("there is nothing to copy", "", (cells[2] as Cell.End).reply)
    }

    @Test
    fun `files are a card of their own, and those of a message stand beside its words`() {
        val sent = Content.Sent(here = true, "Pixel", listOf(SentFile("a.apk", 5, "1")))
        val cells =
            Cells().of(
                talk(
                    false,
                    Row("u", null, Content.Person("Write this\n\n`./voice.m4a`", attached = listOf("pic.png"))),
                    tool("1"),
                    Row("s", null, sent),
                    tool("2"),
                    Row("e", null, Content.TurnEnd(Ending.Done, 5, null, null, null)),
                ),
            )
        assertEquals(listOf("Bubble", "Steps", "Sent", "Steps", "End"), cells.map { it::class.simpleName })
        with(cells[0] as Cell.Bubble) { assertEquals("Write this" to listOf("pic.png", "voice.m4a"), text to attached) }
        assertEquals(sent, (cells[2] as Cell.Sent).sent)
        val alone = Cells().of(talk(false, Row("s", null, sent), Row("e", null, Content.TurnEnd(Ending.Done, 5, null, null, null))))
        assertTrue("to send files is work", (alone.last() as Cell.End).worked)
    }

    @Test
    fun `a limit starts anew in whole minutes, and from a day on in whole hours`() {
        val (minute, day) = 60_000L to 86_400_000L
        fun resets(left: Long) = PlanLimit(null, "", emptyList(), 5, resetsAt = 1_000 + left).resetsIn(1_000)
        assertEquals("the desktop's own cases (limits.rs)", listOf<Long?>(0, 0, minute), listOf(-1L, 0L, 1L).map(::resets))
        assertEquals(listOf<Long?>(10 * minute, 134 * minute), listOf(10 * minute - 5_000, 134 * minute).map(::resets))
        assertEquals(listOf<Long?>(day - minute, day, day + 60 * minute), listOf(day - minute, day, day + minute).map(::resets))
        assertEquals(null, PlanLimit(null, "MONTH", emptyList(), 5).resetsIn(0))
    }

    @Test
    fun `nobody is warned of a limit that has started anew since`() {
        val low = PlanLimit(1, "", emptyList(), 3, nearlyUsedUp = true, resetsAt = 1_000)
        val plan = Plan(listOf(low, low.copy(resetsAt = null), low.copy(nearlyUsedUp = false)), emptyList(), at = 0)
        assertEquals(listOf(2, 1), listOf(999L, 1_000L).map { plan.nearlyUsedUp(it).size })
        assertEquals(listOf(true, false), listOf(119_999L, 120_000L).map(plan::isRecent))
    }

    @Test
    fun `an answer that grows changes its last cell alone`() {
        val cells = Cells()
        val earlier = Row("a", null, Content.Reply("Before"))
        val before = cells.of(talk(true, earlier, Row("b", null, Content.Reply("One\n\nTwo\n\nThr"))))
        val after = cells.of(talk(true, earlier, Row("b", null, Content.Reply("One\n\nTwo\n\nThree\n\nFo"))))
        assertEquals(listOf("a/0", "b/0", "b/1", "b/2", "b/3"), after.map { it.key })
        for (same in 0..1) assertSame(before[same], after[same])
        assertEquals(before[2], after[2])
        assertEquals("Three", ((after[3] as Cell.Prose).block as Block.Paragraph).words.text)
    }

    @Test
    fun `a turn is gone on from where its last answer is saved`() {
        fun branches(vararg rows: Row) = (Cells().of(talk(false, *rows)).last() as Cell.End).branches
        val (saved, unsaved) = Row("a", null, Content.Reply("One", branches = true)) to Row("b", null, Content.Reply("Two"))
        val end = Row("e", null, Content.TurnEnd(Ending.Done, 5, null, null, null))
        assertTrue(branches(unsaved, saved, end))
        assertEquals(false, branches(saved, unsaved, end))
        assertEquals("the turn before it had one", false, branches(saved, end, unsaved, end.copy(id = "f")))
    }

    @Test
    fun `a turn that only answered does not say that it worked`() {
        val cells = Cells().of(talk(false, Row("a", null, Content.Reply("Hi")), Row("e", null, Content.TurnEnd(Ending.Done, 5_000, null, null, null))))
        assertEquals(false, (cells.last() as Cell.End).worked)
    }

    @Test
    fun `the name of a folder is the last part of its path`() {
        assertEquals("coy", folderName("/home/me/coy/"))
        assertEquals("coy", folderName("C:\\Users\\me\\coy"))
        assertEquals("/", folderName("/"))
    }

    @Test
    fun `above a drive lies the computer, and above the one root of a Linux nothing`() {
        fun above(path: String, parent: String?, vararg drives: String) =
            FolderView(path, path, parent, emptyList()).above(drives.map { FolderPlace(FolderPlace.Kind.Drive, it, "") })
        assertEquals("D:\\", above("D:\\work", "D:\\", "C:\\", "D:\\"))
        assertEquals(FolderWay.COMPUTER, above("D:\\", null, "C:\\", "D:\\"))
        assertEquals("a Windows with one drive", FolderWay.COMPUTER, above("C:\\", null, "C:\\"))
        assertEquals("a folder of another computer", FolderWay.COMPUTER, above("\\\\nas\\work", null, "C:\\"))
        assertEquals(null, above("/", null, "/"))
        assertEquals("a Linux with a second disk", FolderWay.COMPUTER, above("/", null, "/", "/mnt/data"))
    }
}
