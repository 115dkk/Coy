package dev.dkk115.coy.model

import dev.dkk115.coy.store.Passing
import dev.dkk115.coy.store.Piece
import dev.dkk115.coy.store.namedIn
import dev.dkk115.coy.store.seen
import dev.dkk115.coy.store.textWith
import dev.dkk115.coy.ui.conversation.SentShown
import dev.dkk115.coy.ui.conversation.Standing
import dev.dkk115.coy.ui.conversation.sentShown
import dev.dkk115.coy.ui.files.mayTryAgain
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class FilesTest {
    private fun file(
        id: String,
        stage: Stage,
        comes: Boolean = true,
        size: Long? = 100,
        held: Long = 0,
        computer: String = "pc",
        at: Long = 0,
        name: String = id,
    ) = Parcel(FileRef(computer, id), comes, name, size, stage = stage, held = held, at = at)

    private fun turn(stage: Stage, asking: Asking, net: Net, word: Word? = null, comes: Boolean = true) =
        turnOf(file("a", stage, comes), asking, net, word?.let { mapOf("a" to it) }.orEmpty())

    @Test
    fun `a file comes by itself on Wi-Fi and asks on mobile data`() {
        assertEquals(Turn.Take, turn(Stage.Offered, Asking.OnMobile, Net.Free))
        assertEquals(Turn.Ask, turn(Stage.Offered, Asking.OnMobile, Net.Metered))
        assertEquals("nobody knows yet what it would cost", Turn.Nobody, turn(Stage.Offered, Asking.OnMobile, Net.None))
    }

    @Test
    fun `the setting asks always or never`() {
        for (net in Net.entries) {
            assertEquals(Turn.Ask, turn(Stage.Offered, Asking.Always, net))
            assertEquals(Turn.Take, turn(Stage.Offered, Asking.Never, net))
        }
        assertEquals("nor when it falls back", Turn.Nobody, turn(Stage.Moving, Asking.Never, Net.Metered))
    }

    @Test
    fun `one that falls back to mobile data stops and asks, whichever way it goes`() {
        for (stage in listOf(Stage.Waiting, Stage.Moving)) {
            for (asking in listOf(Asking.OnMobile, Asking.Always)) {
                for (comes in listOf(true, false)) {
                    assertEquals(Turn.Nobody, turn(stage, asking, Net.Free, comes = comes))
                    assertEquals(Turn.Ask, turn(stage, asking, Net.Metered, comes = comes))
                    assertEquals(Turn.Nobody, turn(stage, asking, Net.Metered, Word.Anywhere, comes))
                    assertEquals(Turn.AwaitsWifi, turn(stage, asking, Net.Metered, Word.WifiOnly, comes))
                }
            }
        }
        assertEquals("one that the person holds asks nothing", Turn.Nobody, turn(Stage.Paused, Asking.OnMobile, Net.Metered))
    }

    /** What is asked about is exactly what the library is told not to move. */
    @Test
    fun `whatever asks does not move, and whatever moves does not ask`() {
        for (stage in listOf(Stage.Waiting, Stage.Moving)) {
            for (asking in Asking.entries) {
                for (net in Net.entries) {
                    for (word in Word.entries + null) {
                        val words = word?.let { mapOf("a" to it) }.orEmpty()
                        val moves = leaveFor(asking, net, words).lets(file("a", stage))
                        val turn = turnOf(file("a", stage), asking, net, words)
                        assertEquals("$stage $asking $net $word", moves || (net == Net.None && word != Word.WifiOnly), turn == Turn.Nobody)
                    }
                }
            }
        }
    }

    @Test
    fun `the files of a computer are one question for each way`() {
        val all =
            mapOf(
                "pc" to
                    Parcels(
                        listOf(file("c", Stage.Offered, at = 3), file("b", Stage.Moving, held = 40, at = 2), file("a", Stage.Moving, comes = false, at = 1)),
                    ),
                "laptop" to Parcels(listOf(file("d", Stage.Offered, computer = "laptop"), file("e", Stage.Done, computer = "laptop"))),
            )
        val asked = questionsOf(all, Asking.OnMobile, Net.Metered, emptyMap())
        assertEquals(listOf(listOf("a"), listOf("b", "c"), listOf("d")), asked.map { question -> question.files.map { it.ref.id } })
        assertEquals("what is still to come", 160L, asked[1].size)
        assertEquals(listOf(true, false, false), asked.map { it.stopped })
        assertTrue(questionsOf(all, Asking.OnMobile, Net.Free, emptyMap()).isEmpty())
        assertEquals("Wi-Fi is no answer to whoever wants to be asked always", false, questionsOf(all, Asking.Always, Net.Free, emptyMap())[0].metered)
    }

    @Test
    fun `what is on its way is one line, without what is asked about`() {
        val all =
            mapOf(
                "pc" to
                    Parcels(
                        listOf(file("a", Stage.Moving, held = 30), file("b", Stage.Paused, held = 10), file("c", Stage.Done), file("d", Stage.Offered)),
                    ),
            )
        val line = trafficOf(all, Asking.OnMobile, Net.Free, emptyMap()).single()
        assertEquals(listOf("a", "b"), line.files.map { it.ref.id })
        assertEquals(listOf(40L, 200L, Stage.Moving), listOf(line.held, line.size, line.stage))
        assertEquals("the one that moves asks now", listOf("b"), trafficOf(all, Asking.OnMobile, Net.Metered, emptyMap()).single().files.map { it.ref.id })
        val waits = trafficOf(all, Asking.OnMobile, Net.Metered, mapOf("a" to Word.WifiOnly)).single()
        assertEquals(1, waits.awaitsWifi)
        assertNull(
            "the size of one is not known",
            trafficOf(mapOf("pc" to Parcels(listOf(file("a", Stage.Unheard, size = null)))), Asking.OnMobile, Net.Free, emptyMap())[0].size,
        )
    }

    @Test
    fun `the speed is told only while it is steady`() {
        val pace = Pace()
        for (second in 0..4) pace.look(second * 1_000L, second * 1_000_000L)
        assertNull("too soon", pace.steady())
        for (second in 5..8) pace.look(second * 1_000L, second * 1_000_000L)
        assertEquals(1_000_000.0, pace.steady()!!.toDouble(), 1_000.0)
        for (second in 9..13) pace.look(second * 1_000L, 8_000_000L)
        assertNull("it has stopped", pace.steady())
        pace.look(30_000, 9_000_000)
        assertNull("after a break it begins anew", pace.steady())
        val even = Pace()
        // Four looks in each second are no more than one.
        for (quarter in 0..40) even.look(quarter * 250L, quarter * 50_000L)
        assertNotNull(even.steady())
    }

    @Test
    fun `a piece knows what has become of its file`() {
        val piece = Piece("a", "a.m4a")
        fun state(vararg files: Parcel, known: Boolean = true, ready: Set<String> = emptySet()) = piece.state(Parcels(files.toList(), known), ready)
        assertEquals(PieceState.Going(null), state(ready = setOf("a")))
        assertEquals("the computer has not said what there is", PieceState.Going(null), state(known = false))
        assertEquals("nobody knows it any more", PieceState.Lost(null), state())
        assertEquals(PieceState.Going(file("a", Stage.Paused)), state(file("a", Stage.Paused)))
        assertEquals(PieceState.Lost(file("a", Stage.Failed)), state(file("a", Stage.Failed)))
        assertEquals(PieceState.There, state(file("a", Stage.Done)))
        assertEquals("the computer has forgotten it since", PieceState.There, piece.copy(landed = true).state(Parcels(emptyList(), true), emptySet()))
    }

    @Test
    fun `the agent is told the name that the file has in its folder`() {
        // Of one that was picked in the app nobody knows the name at first.
        val pieces = listOf(Piece("a", "voice.m4a"), Piece("b", ""))
        val there = pieces.seen(Parcels(listOf(file("a", Stage.Done, name = "voice (2).m4a"), file("b", Stage.Moving))))
        assertEquals(listOf(Piece("a", "voice (2).m4a", landed = true), Piece("b", "b")), there)
        assertEquals("Write this down\n\n`./voice (2).m4a`", textWith("Write this down", there.take(1)))
        assertEquals("a file alone is a message too", "`./voice (2).m4a`", textWith(" ", there.take(1)))
        assertEquals("Hello", textWith("Hello", emptyList()))
        assertEquals("``./a`b``", textWith("", listOf(Piece("a", "a`b", true))))
        val many = textWith("All", List(3_000) { Piece("$it", "$it.jpg", true) })
        assertTrue(many, many.endsWith("`./19.jpg`\n… +2980"))
    }

    @Test
    fun `what the agent was told of files is taken out of the message again`() {
        fun back(text: String, vararg names: String) = namedIn(textWith(text, names.map { Piece(it, it, true) }))
        assertEquals("Write this down" to listOf("voice (2).m4a", "a`b", "c.d"), back("Write this down", "voice (2).m4a", "a`b", "c.d"))
        assertEquals("" to listOf("voice.m4a"), back("", "voice.m4a"))
        assertEquals("One\n\nTwo" to listOf("x"), back("One\n\nTwo", "x"))
        val (text, names) = back("All", *Array(3_000) { "$it.jpg" })
        assertEquals("All" to listOf("19.jpg", "+2980"), text to names.takeLast(2))
        // What the person has typed stays where it is.
        for (own in listOf("See `./a.txt`", "Run\n`./a.sh`\nfirst", "Run\n\n`./a.sh`\nfirst", "Hello", "", "``` ./a ```")) {
            assertEquals(own to emptyList<String>(), namedIn(own))
        }
        // Two that waited for the turn went as one.
        assertEquals("One\nTwo" to listOf("a", "b"), namedIn("One\n\n`./a`\nTwo\n\n`./b`", several = true))
        assertEquals("Two" to listOf("a"), namedIn("`./a`\nTwo", several = true))
    }

    @Test
    fun `a card knows of a file what the computer has said, and of another phone's nothing`() {
        val moving = file("a", Stage.Moving)
        val shown = SentShown(mapOf("a" to moving), known = true, turns = mapOf("a" to Turn.AwaitsWifi))
        fun stands(id: String?, here: Boolean = true, known: Boolean = true) =
            shown.copy(known = known).stands(SentFile(id.orEmpty(), 1, id, "folder".takeIf { id == null }), here)
        assertEquals(Standing.Here(moving, Turn.AwaitsWifi), stands("a"))
        assertEquals(Standing.Forgotten, stands("b"))
        assertEquals("it may still say so", Standing.Unsaid, stands("b", known = false))
        assertEquals(listOf(Standing.Unsaid, Standing.Unsaid), listOf("a", "b").map { stands(it, here = false) })
        assertEquals(Standing.Kept("folder"), stands(null, here = false))
    }

    @Test
    fun `the files of a card are its own, and of a computer that is given up nothing is said`() {
        val files = Parcels(listOf(file("a", Stage.Done), file("b", Stage.Moving), file("c", Stage.Moving, comes = false)), known = true)
        val passing = Passing(mapOf("pc" to files), Asking.OnMobile, Net.Metered)
        val there = Computer("pc", "Office", Link.Online("1"))
        fun of(computer: Computer?) = sentShown(passing, { 5 }, computer, setOf("a", "b", "c", "d"))
        assertEquals(setOf("a", "b"), of(there).files.keys)
        assertEquals(Turn.Ask, of(there).turns["b"])
        assertEquals(listOf(true, false, false), listOf(there, there.copy(link = Link.Ended(End.Removed)), null).map { of(it).known })
    }

    @Test
    fun `with a computer that is too old nobody can try again`() {
        fun may(why: Hitch, comes: Boolean = false) = file("a", Stage.Failed, comes = comes).copy(why = why).mayTryAgain
        assertEquals(listOf(false, false, true), listOf(Hitch.TooOld, Hitch.NoSession, Hitch.NoSpace).map(::may))
    }
}
