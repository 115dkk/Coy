package dev.dkk115.coy.words

import android.content.res.Resources
import android.text.format.DateFormat
import dev.dkk115.coy.R
import java.time.Instant
import java.time.LocalTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.time.temporal.ChronoUnit
import java.util.Locale

/** How long something took or takes, as the desktop writes it: `1m 05s`. Empty under a second. */
fun Resources.elapsed(ms: Long): String {
    val total = ms / 1_000
    if (total <= 0) return ""
    val parts =
        listOf(
            total / 86_400 to R.string.days_short,
            total / 3_600 % 24 to R.string.hours_short,
            total / 60 % 60 to R.string.minutes_short,
            total % 60 to R.string.seconds_short,
        )
    val first = parts.indexOfFirst { it.first > 0 }
    val last = parts.indexOfLast { it.first > 0 }
    return parts.subList(first, last + 1).withIndex().joinToString(" ") { (place, part) ->
        // Minutes and seconds keep two digits, as on a clock.
        val digits = place > 0 && part.second != R.string.hours_short
        text(part.second, if (digits) "%02d".format(part.first) else "${part.first}").replace(' ', NO_BREAK)
    }
}

/** How long ago something was, for a person who looks at a list: the time of day once it is more than some hours. */
fun Resources.ago(at: Long, now: Long, zone: ZoneId = ZoneId.systemDefault()): String {
    val minutes = (now - at) / 60_000
    return when {
        minutes < 1 -> text(R.string.just_now)
        minutes < 60 -> counted(R.plurals.minutes_ago, minutes.toInt()).replace(' ', NO_BREAK)
        minutes < 6 * 60 -> counted(R.plurals.hours_ago, (minutes / 60).toInt()).replace(' ', NO_BREAK)
        else -> moment(at, now, zone)
    }
}

/** When something was, as short as it can be told apart: a time today, else a day. */
fun Resources.moment(at: Long, now: Long, zone: ZoneId = ZoneId.systemDefault()): String {
    val then = Instant.ofEpochMilli(at).atZone(zone)
    val today = Instant.ofEpochMilli(now).atZone(zone).toLocalDate()
    return when (ChronoUnit.DAYS.between(then.toLocalDate(), today)) {
        0L -> clock(at, zone)
        1L -> text(R.string.yesterday)
        else -> then.format(DateTimeFormatter.ofPattern(pattern(if (then.year == today.year) "MMMd" else "yMMMd"), written))
    }
}

/**
 * When something is to happen, beside other words: the time alone for today, and with its day otherwise. [stays]: the words are read on another
 * day too, as those of a notification are, so that a day is called by its name.
 */
fun Resources.dayAndTime(at: Long, now: Long, stays: Boolean = false, zone: ZoneId = ZoneId.systemDefault()): String {
    val time = clock(at, zone)
    return when (val day = dayOf(at, now, stays, zone)) {
        Day.Today -> time
        Day.Tomorrow -> text(R.string.tomorrow_at, time)
        is Day.Named -> "${day.name} $time"
    }
}

/** That the computer goes on by itself with a conversation, and when. */
fun Resources.goesOn(at: Long, now: Long, stays: Boolean = false, zone: ZoneId = ZoneId.systemDefault()): String {
    val time = clock(at, zone)
    return when (val day = dayOf(at, now, stays, zone)) {
        Day.Today -> text(R.string.goes_on_at, time)
        Day.Tomorrow -> text(R.string.goes_on_tomorrow, time)
        is Day.Named -> text(R.string.goes_on_day, day.name, time)
    }
}

private sealed interface Day {
    data object Today : Day

    data object Tomorrow : Day

    data class Named(val name: String) : Day
}

/** As the desktop calls the days to come (`goes_on.rs`): by their names while they are near, and by the date otherwise. */
private fun Resources.dayOf(at: Long, now: Long, stays: Boolean, zone: ZoneId): Day {
    val then = Instant.ofEpochMilli(at).atZone(zone)
    val today = Instant.ofEpochMilli(now).atZone(zone).toLocalDate()
    val away = ChronoUnit.DAYS.between(today, then.toLocalDate())
    return when {
        away == 0L -> Day.Today
        away == 1L && !stays -> Day.Tomorrow
        away in 1..6 -> Day.Named(then.format(DateTimeFormatter.ofPattern("EEEE", written)))
        else -> Day.Named(then.format(DateTimeFormatter.ofPattern(pattern(if (then.year == today.year) "MMMd" else "yMMMd"), written)))
    }
}

/** Between two words that stay on one line. */
private const val NO_BREAK = '\u00a0'

/** Whether the phone writes 24 hours, as the person has set it; null where nobody has asked it. Resources do not know that, so the app says it. */
@Volatile var in24Hours: () -> Boolean? = { null }

/** The time of day. */
fun Resources.clock(at: Long, zone: ZoneId = ZoneId.systemDefault()): String = clock(Instant.ofEpochMilli(at).atZone(zone).toLocalTime())

fun Resources.clock(time: LocalTime): String {
    val written = in24Hours()?.let { DateTimeFormatter.ofPattern(pattern(if (it) "Hm" else "hm"), written) }
    return time
        .format(written ?: DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT).withLocale(this.written))
        .replace(' ', NO_BREAK)
        .replace('\u202f', NO_BREAK)
}

private fun Resources.pattern(skeleton: String) = DateFormat.getBestDateTimePattern(written, skeleton)

/** Times are written in the language of the words around them. */
internal val Resources.written: Locale
    get() = configuration.locales[0].takeIf { language.startsWith(it.language) } ?: Locale.forLanguageTag(language)
