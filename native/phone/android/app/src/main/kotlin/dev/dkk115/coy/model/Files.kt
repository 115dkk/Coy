package dev.dkk115.coy.model

import dev.dkk115.coy.store.Inside
import dev.dkk115.coy.store.Piece

data class FileRef(val computer: String, val id: String)

/** One file on its way between this phone and a computer, or one that was. */
data class Parcel(
    val ref: FileRef,
    /** It comes to this phone; else it goes to the computer. */
    val comes: Boolean,
    val name: String,
    /** Null for one that is sent and that nobody has looked at yet. */
    val size: Long?,
    /** The session whose agent sends it; null when a person does. */
    val agent: SessionRef? = null,
    /** What it is for, in the words of whoever sends it. */
    val note: String? = null,
    /** The conversation in whose folder it lands; null for the computer's downloads. */
    val session: SessionRef? = null,
    val stage: Stage,
    val why: Hitch? = null,
    /** The bytes that have passed. */
    val held: Long = 0,
    /** Where it landed on this phone. */
    val place: String? = null,
    /** When it was offered, and when it last came to another [stage] (epoch ms). */
    val at: Long = 0,
    val changedAt: Long = at,
    /** The computer has heard of it, and of everything that the person did to it. */
    val told: Boolean = true,
) {
    val isOver: Boolean get() = stage == Stage.Done || stage == Stage.Refused || stage == Stage.Cancelled || stage == Stage.Failed

    /** Agreed, and not there yet. */
    val isGoing: Boolean get() = stage == Stage.Unheard || stage == Stage.Waiting || stage == Stage.Moving || stage == Stage.Paused
}

enum class Stage {
    /** The computer has not heard of it: it is away, or has much to do. */
    Unheard,

    /** The computer offers it, and nobody has answered. */
    Offered,

    /** Agreed, and its turn is to come. */
    Waiting,
    Moving,
    Paused,

    /** It is there, whole. */
    Done,
    Refused,
    Cancelled,
    Failed,
}

/** Why a file did not get through. */
enum class Hitch {
    /** It was changed after it was sent. */
    Changed,

    /** No room where it was to go. */
    NoSpace,

    /** It cannot be read where it is. */
    Unreadable,

    /** It cannot be written where it was to go. */
    Unwritable,

    /** Whoever sent it does not know it any more. */
    Unknown,

    /** The computer let go of this phone. */
    PhoneRemoved,
    Protocol,

    /** The conversation is gone. */
    NoSession,
    NoDownloads,

    /** The computer's Coy is from before there were files. */
    TooOld,
    Refused,
    ;

    /** Whether it can go on from where it stopped, once the person has seen to it. */
    val mayGoOn: Boolean get() = this != Changed && this != Unknown && this != PhoneRemoved
}

/** The files of one computer, the newest first. [known]: the computer has said what there is. */
data class Parcels(val all: List<Parcel> = emptyList(), val known: Boolean = false)

/** What the phone is connected over. */
enum class Net {
    None,

    /** Wi-Fi that costs nothing by the byte. */
    Free,

    /** Mobile data, or a Wi-Fi that counts like it: another phone's hotspot. */
    Metered,
}

/** When the person is asked about a file: the setting. */
enum class Asking { Always, OnMobile, Never }

/** What the person has said for one file. Without a word it goes over Wi-Fi, and has to be asked for on mobile data. */
enum class Word { Anywhere, WifiOnly }

/** Which files may move now. The library lets go of every other one, so what is shown goes by the same. */
data class Leave(val all: Boolean, val these: Set<String>) {
    fun lets(file: Parcel) = all || file.ref.id in these
}

fun leaveFor(asking: Asking, net: Net, words: Map<String, Word>): Leave =
    Leave(all = net == Net.Free || asking == Asking.Never, these = words.filterValues { it == Word.Anywhere }.keys)

/** What has to be done about a file by somebody else than the computer. */
enum class Turn {
    Nobody,

    /** The app takes it by itself. */
    Take,

    /** The person is asked. */
    Ask,

    /** The person has said to wait for Wi-Fi. */
    AwaitsWifi,
}

fun turnOf(file: Parcel, asking: Asking, net: Net, words: Map<String, Word>): Turn {
    val word = words[file.ref.id]
    return when (file.stage) {
        Stage.Offered -> {
            when {
                word != null || asking == Asking.Never -> Turn.Take

                asking == Asking.Always -> Turn.Ask

                net == Net.Free -> Turn.Take

                net == Net.Metered -> Turn.Ask

                // Nothing can be fetched now, and what it would cost is seen once there is a network.
                else -> Turn.Nobody
            }
        }

        // It was agreed to, and what it goes over is another thing now than it was.
        Stage.Waiting, Stage.Moving -> {
            when {
                leaveFor(asking, net, words).lets(file) -> Turn.Nobody
                word == Word.WifiOnly -> Turn.AwaitsWifi
                net == Net.Metered -> Turn.Ask
                else -> Turn.Nobody
            }
        }

        else -> {
            Turn.Nobody
        }
    }
}

/** What the person is asked about files, once for all of a computer that go the same way. */
data class FileQuestion(
    val computer: String,
    val comes: Boolean,
    /** The oldest first. */
    val files: List<Parcel>,
    /** It is about mobile data. Else the person wants to be asked about every file, and Wi-Fi is no answer. */
    val metered: Boolean,
) {
    val size: Long get() = files.sumOf { (it.size ?: 0) - it.held }.coerceAtLeast(0)

    /** They were on their way over Wi-Fi. */
    val stopped: Boolean get() = files.all { it.stage != Stage.Offered }
}

fun questionsOf(all: Map<String, Parcels>, asking: Asking, net: Net, words: Map<String, Word>): List<FileQuestion> = all.flatMap { (computer, parcels) ->
    val asked = parcels.all.filter { turnOf(it, asking, net, words) == Turn.Ask }.sortedBy { it.at }
    asked.groupBy { it.comes }.map { (comes, files) -> FileQuestion(computer, comes, files, metered = net == Net.Metered) }
}

/** The files of one computer that are on their way, as one line. */
data class Traffic(
    val computer: String,
    val files: List<Parcel>,
    /** Those that wait for Wi-Fi because the person said so. */
    val awaitsWifi: Int = 0,
) {
    val held: Long get() = files.sumOf { it.held }

    /** Null as long as the size of one is not known. */
    val size: Long? get() = files.map { it.size ?: return null }.sum()

    /** What is to be said of all of them: the liveliest one speaks. */
    val stage: Stage get() = LIVELY.first { stage -> files.any { it.stage == stage } }

    private companion object {
        val LIVELY = listOf(Stage.Moving, Stage.Waiting, Stage.Unheard, Stage.Paused)
    }
}

/** What is on its way, without what the person is asked about. */
fun trafficOf(all: Map<String, Parcels>, asking: Asking, net: Net, words: Map<String, Word>): List<Traffic> = all.mapNotNull { (computer, parcels) ->
    val going = parcels.all.filter { it.isGoing }.map { it to turnOf(it, asking, net, words) }.filter { (_, turn) -> turn != Turn.Ask }
    if (going.isEmpty()) null else Traffic(computer, going.map { it.first }, going.count { it.second == Turn.AwaitsWifi })
}

/** What has become of the file behind a piece of a message. */
sealed interface PieceState {
    /** Null while the app is still getting it ready. */
    data class Going(val file: Parcel?) : PieceState

    data object There : PieceState

    /** It will not come by itself. [file]: null when nobody knows of it any more. */
    data class Lost(val file: Parcel?) : PieceState
}

/** [ready]: the ids of the files that the app is still getting ready. */
fun Piece.state(files: Parcels?, ready: Set<String>): PieceState {
    when (inside?.state) {
        Inside.State.Ready -> return PieceState.There
        Inside.State.Preparing -> return PieceState.Going(null)
        Inside.State.TooLarge, Inside.State.Unreadable -> return PieceState.Lost(null)
        null -> Unit
    }
    val file = files?.all?.find { it.ref.id == id }
    return when {
        landed || file?.stage == Stage.Done -> PieceState.There
        file == null -> if (id !in ready && files?.known == true) PieceState.Lost(null) else PieceState.Going(null)
        file.isOver -> PieceState.Lost(file)
        else -> PieceState.Going(file)
    }
}

/** How fast a file is, when that says something: a number that jumps tells nobody anything. */
class Pace {
    private data class Look(val at: Long, val held: Long)

    private val looks = ArrayDeque<Look>()

    fun look(at: Long, held: Long) {
        val last = looks.lastOrNull()
        if (last != null && (held < last.held || at - last.at > GAP_MS)) looks.clear()
        if (last != null && looks.isNotEmpty() && at - last.at < EVERY_MS) return
        looks.addLast(Look(at, held))
        while (at - looks.first().at > WINDOW_MS) looks.removeFirst()
    }

    /** Bytes in a second; null while it is not steady. */
    fun steady(): Long? {
        val first = looks.firstOrNull() ?: return null
        val last = looks.last()
        if (last.at - first.at < ENOUGH_MS) return null
        val middle = looks[looks.size / 2]
        val before = (middle.held - first.held) * 1_000.0 / (middle.at - first.at).coerceAtLeast(1)
        val after = (last.held - middle.held) * 1_000.0 / (last.at - middle.at).coerceAtLeast(1)
        val whole = (last.held - first.held) * 1_000.0 / (last.at - first.at)
        val steady = whole > 0 && kotlin.math.abs(before - after) <= whole * UNEVEN
        return if (steady) whole.toLong() else null
    }

    private companion object {
        const val EVERY_MS = 900L
        const val GAP_MS = 4_000L
        const val WINDOW_MS = 10_000L
        const val ENOUGH_MS = 5_000L
        const val UNEVEN = 0.4
    }
}
