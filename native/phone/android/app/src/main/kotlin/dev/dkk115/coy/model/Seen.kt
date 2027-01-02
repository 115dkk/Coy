package dev.dkk115.coy.model

/** A file that an address names, and the line in it, from 1. */
data class FileAt(val path: String, val line: Int? = null)

enum class SeenKind { Text, Markdown, Picture, Document, Other }

/** A file of a computer as it was found there. [root] and [rel] are what the computer knows it by. */
data class SeenFile(
    val root: String,
    val rel: String,
    val path: String,
    val name: String,
    val folder: String,
    val kind: SeenKind,
    val size: Long,
    val changed: Long? = null,
)

/** A part of a text. [next]: where the rest begins, in the computer's own count, which is not that of a [String]; null at the end. */
data class SeenText(val text: String, val next: Int? = null, val binary: Boolean = false)

/** [width] and [height] are those of the original. The [bytes] can be of a smaller one. */
class SeenPicture(val bytes: ByteArray, val width: Int, val height: Int)

/** One page of a document as a picture. [revision] is another one once the document has changed. */
class SeenPage(val count: Int, val width: Int, val height: Int, val bytes: ByteArray, val revision: String)

/** Why a file of the computer is not shown. */
sealed interface SeenTrouble {
    /** The computer's Coy does not show its files yet. */
    data object OldComputer : SeenTrouble

    data object Gone : SeenTrouble

    data object NotAFile : SeenTrouble

    /** It is in none of the computer's projects. */
    data object Outside : SeenTrouble

    data object Denied : SeenTrouble

    data object TooLarge : SeenTrouble

    /** The computer has no program that makes pages of it. */
    data object NoOffice : SeenTrouble

    data class Password(val wrong: Boolean) : SeenTrouble

    /** It has a password, and the computer cannot open it with one. */
    data object Locked : SeenTrouble

    /** [detail]: in the words of the program that could not read it. */
    data class Damaged(val detail: String) : SeenTrouble

    data object Away : SeenTrouble

    data object Failed : SeenTrouble
}

class SeenException(val why: SeenTrouble) : Exception(why.toString())

/** The file that a link in a file leads to. One that does not say where it begins is meant from [folder], the folder of that file. */
fun FileAt.from(folder: String): FileAt {
    val whole = path.startsWith('/') || path.startsWith('\\') || path.startsWith("~/") || DRIVE.containsMatchIn(path)
    return if (whole) this else copy(path = "${folder.trimEnd('/', '\\')}/$path")
}

private val DRIVE = Regex("^[A-Za-z]:")
