package dev.dkk115.coy.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.snapshots.SnapshotStateList
import dev.dkk115.coy.model.ChangesOf
import dev.dkk115.coy.model.RequestRef
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.ui.settings.Licence

/** Where the person can be in the app. */
sealed interface Place {
    data object Home : Place

    data class Talk(val ref: SessionRef) : Place

    /** A task that was sent and has no session yet: by its name in the outbox. */
    data class Starting(val id: String) : Place

    data class Asked(val ref: RequestRef) : Place

    /** The chat beside a conversation, about it. */
    data class Side(val ref: SessionRef) : Place

    /** What has changed in files. */
    data class Changes(val of: ChangesOf) : Place

    /** Where tasks are looked for, and what is archived. */
    data object Find : Place

    data object Settings : Place

    /** One computer in the settings. */
    data class AComputer(val id: String) : Place

    /** A page of what is set on a computer itself: "" is the first one. */
    data class Config(val computer: String, val page: String) : Place

    /** The hooks of a computer, among its settings. */
    data class Hooks(val computer: String) : Place

    data object About : Place

    data class License(val which: Licence) : Place

    /** The files that pass between the phone and one computer. */
    data class Files(val computer: String) : Place

    /** Where a folder of a computer is looked for, for the next task. */
    data class Folders(val computer: String) : Place

    /** A page that a program on the computer serves to itself. */
    data class Page(val computer: String, val address: String) : Place

    /** A file of the computer that an answer in the session [ref] names, by a [path] as it stands there. [line]: from 1. */
    data class File(val ref: SessionRef, val path: String, val line: Int? = null) : Place

    /** How files are received, in the settings. */
    data object Receiving : Place

    /** Where one more computer is connected. */
    data object Pairing : Place
}

/** The way that the person has gone, [Place.Home] first. */
class Places(val stack: SnapshotStateList<Place> = mutableStateListOf(Place.Home)) {
    fun go(place: Place) {
        if (stack.last() != place) stack += place
    }

    fun back() {
        if (stack.size > 1) stack.removeAt(stack.lastIndex)
    }

    fun home() {
        while (stack.size > 1) stack.removeAt(stack.lastIndex)
    }

    /** To [place], and back to it where the person has come from there. */
    fun backTo(place: Place) {
        if (place in stack) while (stack.last() != place) stack.removeAt(stack.lastIndex) else go(place)
    }

    /** From the list on a tablet: what was open beside it is left. */
    fun goFromHome(place: Place) {
        home()
        go(place)
    }

    /** The screens that go on under the name of another one. */
    private val names = HashMap<Place, String>()

    /** What tells one screen from another: a change of it is shown as a step to another place. */
    fun name(place: Place): String = names[place] ?: place.toString()

    /** The task has its session now, wherever on the way it is. For the person it is the same screen. */
    fun started(id: String, ref: SessionRef) {
        val at = stack.indexOf(Place.Starting(id))
        if (at < 0) return
        val talk = Place.Talk(ref)
        names[talk] = name(stack[at])
        stack[at] = talk
    }

    fun drop(place: Place) {
        if (place != Place.Home) stack.remove(place)
    }

    /** What [from] was about is gone, and the person is at [to] instead, unless they have left it already. */
    fun moved(from: Place, to: Place) {
        if (from !in stack) return
        drop(from)
        if (to !in stack) go(to)
    }

    companion object {
        /** Kept as words, so that an app that was ended opens where it was left. */
        val Saver =
            listSaver<Places, List<String>>(
                save = { places -> places.stack.map(::wordsOf) },
                restore = { saved ->
                    val places = saved.mapNotNull(::place).ifEmpty { listOf(Place.Home) }
                    Places(mutableStateListOf<Place>().apply { addAll(places) })
                },
            )

        fun wordsOf(place: Place): List<String> = when (place) {
            Place.Home -> listOf("home")
            Place.Find -> listOf("find")
            Place.Settings -> listOf("settings")
            Place.Pairing -> listOf("pairing")
            is Place.AComputer -> listOf("computer", place.id)
            is Place.Config -> listOf("config", place.computer, place.page)
            is Place.Hooks -> listOf("hooks", place.computer)
            Place.About -> listOf("about")
            is Place.Files -> listOf("files", place.computer)
            is Place.Folders -> listOf("folders", place.computer)
            is Place.Page -> listOf("page", place.computer, place.address)
            is Place.File -> listOfNotNull("file", place.ref.computer, place.ref.session, place.path, place.line?.toString())
            Place.Receiving -> listOf("receiving")
            is Place.License -> listOf("licence", place.which.name)
            is Place.Talk -> listOf("talk", place.ref.computer, place.ref.session)
            is Place.Side -> listOf("side", place.ref.computer, place.ref.session)
            is Place.Starting -> listOf("starting", place.id)
            is Place.Changes -> listOfNotNull("changes", place.of.ref.computer, place.of.ref.session, (place.of as? ChangesOf.ATurn)?.checkpoint)
            is Place.Asked -> listOf("asked", place.ref.computer, place.ref.id)
        }

        fun place(words: List<String>): Place? = when (words.firstOrNull()) {
            "home" -> {
                Place.Home
            }

            "find" -> {
                Place.Find
            }

            "settings" -> {
                Place.Settings
            }

            "pairing" -> {
                Place.Pairing
            }

            "computer" -> {
                Place.AComputer(words[1])
            }

            "config" -> {
                Place.Config(words[1], words[2])
            }

            "hooks" -> {
                Place.Hooks(words[1])
            }

            "about" -> {
                Place.About
            }

            "files" -> {
                Place.Files(words[1])
            }

            "folders" -> {
                Place.Folders(words[1])
            }

            "page" -> {
                Place.Page(words[1], words[2])
            }

            "file" -> {
                Place.File(SessionRef(words[1], words[2]), words[3], words.getOrNull(4)?.toIntOrNull())
            }

            "receiving" -> {
                Place.Receiving
            }

            "licence" -> {
                Licence.entries.find { it.name == words[1] }?.let(Place::License)
            }

            "talk" -> {
                Place.Talk(SessionRef(words[1], words[2]))
            }

            "side" -> {
                Place.Side(SessionRef(words[1], words[2]))
            }

            "starting" -> {
                Place.Starting(words[1])
            }

            "changes" -> {
                SessionRef(words[1], words[2]).let { ref ->
                    Place.Changes(words.getOrNull(3)?.let { ChangesOf.ATurn(ref, it) } ?: ChangesOf.AProject(ref))
                }
            }

            "asked" -> {
                Place.Asked(RequestRef(words[1], words[2]))
            }

            else -> {
                null
            }
        }
    }
}

@Composable
fun rememberPlaces(): Places = rememberSaveable(saver = Places.Saver) { Places() }

/** A place as words, to be kept or handed over. */
fun Place.words(): List<String> = Places.wordsOf(this)
