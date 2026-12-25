package dev.dkk115.coy.words

import android.content.res.Resources
import android.icu.text.NumberFormat
import dev.dkk115.coy.R
import dev.dkk115.coy.model.FileQuestion
import dev.dkk115.coy.model.Hitch
import dev.dkk115.coy.model.Parcel
import dev.dkk115.coy.model.Stage
import dev.dkk115.coy.ui.parts.withoutDisguise

/** The units of a size, from the byte on, where a language has signs of its own for them. */
private val UNITS = mapOf("fr" to listOf("o", "Ko", "Mo", "Go", "To"), "ru" to listOf("Б", "КБ", "МБ", "ГБ", "ТБ"))
private val USUAL = listOf("B", "KB", "MB", "GB", "TB")

/** A size by thousands, as the desktop writes it: `35 B`, `1.2 GB`. The number and its unit stay on one line. */
fun Resources.bytes(count: Long): String {
    var amount = count.toDouble()
    var unit = 0
    // What would be written as 1000 is one of the next unit.
    while (amount >= 999.5 && unit < USUAL.lastIndex) {
        amount /= 1_000
        unit++
    }
    val number = NumberFormat.getInstance(written).apply { maximumFractionDigits = if (unit > 1 && amount < 9.95) 1 else 0 }.format(amount)
    // The phone's own words for it leave the space out in some languages: `35byte`.
    return "$number\u00a0${(UNITS[language] ?: USUAL)[unit]}"
}

/** How much has passed: `340 MB of 1.2 GB`. */
fun Resources.amount(held: Long, size: Long?): String = if (size == null) bytes(held) else text(R.string.file_amount, bytes(held), bytes(size))

/** [part]: from 0 to 1. */
fun Resources.percent(part: Float): String = NumberFormat.getPercentInstance(written).format(kotlin.math.floor(part * 100.0) / 100)

fun Resources.speed(perSecond: Long): String = text(R.string.file_speed, bytes(perSecond)).replace("/", "\u2060/\u2060")

/** A file that is not moving, as it stands. [there]: its computer is. [awaitsWifi]: the person said that it can wait for that. */
fun Resources.stageWords(stage: Stage, comes: Boolean, there: Boolean, awaitsWifi: Boolean = false): String = when {
    awaitsWifi -> text(if (comes) R.string.file_later_wifi else R.string.file_sends_wifi)
    stage == Stage.Paused -> text(R.string.files_paused)
    !there -> text(if (stage == Stage.Unheard) R.string.file_unheard else R.string.file_goes_on)
    else -> text(R.string.file_waiting)
}

/** What a question about files says. [what]: the name of the file, or how many they are. [why]: who sends them. */
data class QuestionWords(val title: String, val what: String, val size: String, val why: String?, val note: String?)

/** [session]: the title of the one whose agent sends it. */
fun Resources.questionWords(question: FileQuestion, session: String?, computer: String? = null): QuestionWords {
    val one = question.files.singleOrNull()
    val title =
        when {
            !question.metered -> R.string.file_ask
            question.stopped && question.comes -> R.string.file_ask_mobile_on
            question.comes -> R.string.file_ask_mobile
            else -> R.string.file_ask_mobile_send
        }
    val size = bytes(question.size)
    // Of one that was stopped the rest is what it still costs.
    val left = if (question.files.any { it.held > 0 }) text(R.string.file_left, size) else size
    val what = one?.name?.let(::withoutDisguise) ?: counted(R.plurals.files, question.files.size)
    val why =
        when {
            !question.comes -> null
            session != null -> text(R.string.file_from_session, session)
            question.files.any { it.agent != null } -> text(R.string.file_from_agent)
            computer != null -> text(R.string.file_from, computer)
            else -> text(R.string.file_from_computer)
        }
    return QuestionWords(text(title), what, left, why, one?.note)
}

/** Why an agent's file was not sent, by the core's word for it (`files/send`, and the tool). */
fun Resources.keptWords(why: String): String = text(
    when (why) {
        "noSuchFile" -> R.string.kept_no_file
        "notAFile" -> R.string.kept_not_a_file
        "folder" -> R.string.kept_folder
        "unreadable" -> R.string.kept_unreadable
        "refused" -> R.string.kept_refused
        "declined" -> R.string.kept_declined
        "nobodyToAsk" -> R.string.kept_nobody
        "stopped" -> R.string.kept_stopped
        "tooMany" -> R.string.kept_too_many
        "noSuchPhone" -> R.string.kept_no_phone
        "storage" -> R.string.kept_storage
        else -> R.string.kept_other
    },
)

/** Why a file did not get through, and what helps. */
fun Resources.hitchWords(why: Hitch?, comes: Boolean): String = text(
    when (why) {
        Hitch.Changed -> if (comes) R.string.file_changed_there else R.string.file_changed_here
        Hitch.NoSpace -> if (comes) R.string.file_no_space_here else R.string.file_no_space_there
        Hitch.Unreadable -> if (comes) R.string.file_unreadable_there else R.string.file_unreadable_here
        Hitch.Unwritable -> if (comes) R.string.file_unwritable_here else R.string.file_unwritable_there
        Hitch.Unknown -> if (comes) R.string.file_unknown_there else R.string.file_unknown_here
        Hitch.PhoneRemoved -> R.string.file_phone_removed
        Hitch.NoSession -> R.string.file_no_session
        Hitch.NoDownloads -> R.string.file_no_downloads
        Hitch.TooOld -> R.string.file_too_old
        Hitch.Refused -> R.string.file_refused_there
        Hitch.Protocol, null -> R.string.file_protocol
    },
)

fun Resources.lostTitle(files: List<Parcel>): String = text(
    if (files.all { it.comes }) {
        R.string.note_file_lost_coming
    } else if (files.none { it.comes }) {
        R.string.note_file_lost_going
    } else {
        R.string.note_file_lost
    },
)

fun Resources.lostLine(file: Parcel, alone: Boolean): String {
    val name = withoutDisguise(file.name)
    return if (alone) "$name\n${hitchWords(file.why, file.comes)}" else name
}
