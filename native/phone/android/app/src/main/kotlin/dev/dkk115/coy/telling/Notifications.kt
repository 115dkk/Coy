package dev.dkk115.coy.telling

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.graphics.Typeface
import android.graphics.drawable.Icon
import android.text.TextPaint
import android.util.TypedValue
import dev.dkk115.coy.MainActivity
import dev.dkk115.coy.R
import dev.dkk115.coy.markdown.plainWords
import dev.dkk115.coy.model.Asks
import dev.dkk115.coy.model.Decision
import dev.dkk115.coy.model.Fate
import dev.dkk115.coy.model.RequestRef
import dev.dkk115.coy.ui.Place
import dev.dkk115.coy.ui.parts.about
import dev.dkk115.coy.ui.parts.withoutDisguise
import dev.dkk115.coy.ui.words
import dev.dkk115.coy.words.Action
import dev.dkk115.coy.words.CoreText
import dev.dkk115.coy.words.counted
import dev.dkk115.coy.words.text

/** The kinds of notification, each of which the person can turn off or silence in the phone's settings. */
enum class Kind(val id: String, val title: Int, val importance: Int) {
    Requests("requests", R.string.channel_requests, NotificationManager.IMPORTANCE_HIGH),
    Questions("questions", R.string.channel_questions, NotificationManager.IMPORTANCE_HIGH),
    Ended("ended", R.string.channel_ended, NotificationManager.IMPORTANCE_DEFAULT),
    Failed("failed", R.string.channel_failed, NotificationManager.IMPORTANCE_DEFAULT),

    /** That the connection is held. It makes no sound and stands below the others. */
    Staying("staying", R.string.channel_staying, NotificationManager.IMPORTANCE_LOW),
}

/** The notes as notifications of the phone. */
class Notifications(
    private val context: Context,
    /** The app has a lock: nothing is allowed past it, and with [veiled] nothing of it is told. */
    private val locked: () -> Boolean,
    private val veiled: () -> Boolean,
) : Shelf {
    private val manager = context.getSystemService(NotificationManager::class.java)
    private val resources get() = context.resources

    /** Their names are in the language of the phone, so this comes with each start. */
    fun open() = manager.createNotificationChannels(Kind.entries.map { NotificationChannel(it.id, resources.text(it.title), it.importance) })

    override fun put(note: Note, quietly: Boolean) = manager.notify(note.tag, NOTE, note.drawn(quietly))

    override fun take(tag: String) = manager.cancel(tag, NOTE)

    override fun there(): Set<String> = manager.activeNotifications.filter { it.id == NOTE }.mapNotNullTo(HashSet()) { it.tag }

    private fun kind(note: Note) = when (note) {
        is Note.Asks -> if (note.request.asks is Asks.Questions) Kind.Questions else Kind.Requests
        is Note.Ended -> Kind.Ended
        is Note.Failed -> Kind.Failed
    }

    private fun Note.drawn(quietly: Boolean): Notification {
        val bare = bare(this)
        if (veiled()) return bare.setVisibility(Notification.VISIBILITY_PUBLIC).setOnlyAlertOnce(quietly).build()
        val from = listOfNotNull(session.takeIf { this is Note.Asks && it.isNotEmpty() }, computer).joinToString(CoreText.AND)
        // The words are taken away when the phone is locked ([veiled]), but not by an app that was ended by then. So with a lock on the app a
        // locked phone does not show them in any case.
        val seen = if (locked()) Notification.VISIBILITY_SECRET else Notification.VISIBILITY_PRIVATE
        val whole = bare(this).setVisibility(seen).setPublicVersion(bare.build()).setOnlyAlertOnce(quietly)
        if (from.isNotEmpty()) whole.setSubText(from)
        when (this) {
            is Note.Asks -> whole.asks(this)
            is Note.Ended -> whole.says(session.ifEmpty { resources.text(R.string.note_ended) }, said?.let(::plainWords) ?: resources.text(R.string.note_ended))
            is Note.Failed -> whole.says(session.ifEmpty { resources.text(R.string.note_failed) }, reason() ?: resources.text(R.string.note_failed))
        }
        return whole.build()
    }

    private fun Note.Failed.reason() = why?.let { CoreText(resources).failure(it) }?.let { (what, how) -> listOfNotNull(what, how).joinToString("\n") }

    /** What it is, and nothing of what is in it. */
    private fun bare(note: Note): Notification.Builder {
        val kind = kind(note)
        val what =
            when (kind) {
                Kind.Requests -> R.string.note_request
                Kind.Questions -> R.string.note_question
                Kind.Failed -> R.string.note_failed
                Kind.Ended, Kind.Staying -> R.string.note_ended
            }
        return builder(kind).setContentTitle(resources.text(what)).setContentIntent(opens(note.place, note.tag)).setAutoCancel(note !is Note.Asks)
    }

    private fun builder(kind: Kind) =
        Notification.Builder(context, kind.id).setSmallIcon(R.drawable.note).setColor(context.getColor(R.color.note)).setShowWhen(kind != Kind.Staying)

    private fun Notification.Builder.says(title: String, words: String) =
        setContentTitle(title).setContentText(words.lineSequence().first()).setStyle(Notification.BigTextStyle().bigText(words))

    private fun Notification.Builder.asks(note: Note.Asks) {
        val request = note.request
        val fate = note.fate
        if (fate != null && fate != Fate.Failed) {
            val words = listOfNotNull(resources.text(R.string.decision_waits).takeIf { fate is Fate.Going }, request.words().ifEmpty { null })
            says(resources.text(fate.said()), words.joinToString("\n"))
            if (fate !is Fate.Going) setTimeoutAfter(SAID_MS)
            return
        }
        val name =
            when (val asks = request.asks) {
                is Asks.Leave -> {
                    Action.of(asks.tool)?.let { resources.text(R.string.approval_for, resources.text(it.noun)) }
                        ?: resources.text(R.string.approval_needed)
                }

                is Asks.Questions -> {
                    asks.questions.singleOrNull()?.header ?: resources.counted(R.plurals.questions, asks.questions.size)
                }

                is Asks.AtTheComputer -> {
                    resources.text(R.string.permission_request)
                }
            }
        val words = listOfNotNull(resources.text(R.string.decision_failed).takeIf { fate == Fate.Failed }, request.words().ifEmpty { null }, request.reason)
        says(name, words.joinToString("\n"))
        val asks = request.asks
        if (asks is Asks.Leave && fate == null && asks.fits() && !locked()) {
            addAction(answers(request.ref, Decision.Deny(), R.string.deny))
            addAction(answers(request.ref, Decision.Allow, R.string.allow))
        } else {
            addAction(Notification.Action.Builder(null as Icon?, resources.text(R.string.request_whole), opens(note.place, note.tag)).build())
        }
    }

    private fun dev.dkk115.coy.model.Request.words(): String = when (val asks = asks) {
        is Asks.Leave -> asks.target?.let(::withoutDisguise) ?: asks.tool
        is Asks.Questions -> asks.questions.joinToString("\n") { it.text }
        is Asks.AtTheComputer -> asks.about(resources)
    }

    private fun Fate.said(): Int = when (this) {
        // Nothing is allowed before the computer has heard of it.
        is Fate.Going -> R.string.sending

        is Fate.Taken -> if (decision is Decision.Deny) R.string.denied else R.string.allowed

        Fate.TooLate -> R.string.request_over

        Fate.Failed -> R.string.decision_failed
    }

    /**
     * Whether the person reads all of what they would allow in the smallest form of the notification, the one that comes down over another app:
     * a single line. Nobody tells an app how its notifications are laid out, so the line is measured with room to spare. What an edit
     * changes never fits.
     */
    internal fun Asks.Leave.fits(): Boolean {
        val target = target?.let(::withoutDisguise) ?: return Action.of(tool) == null
        if (change != null || '\n' in target) return false
        val screen = resources.displayMetrics
        val paint =
            TextPaint().apply {
                typeface = Typeface.DEFAULT
                textSize = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, LETTERS_SP, screen)
            }
        val room = (minOf(resources.configuration.screenWidthDp, WIDEST_DP) - BESIDE_DP) * screen.density
        return paint.measureText(target) <= room
    }

    private fun opens(place: Place, tag: String): PendingIntent {
        val intent = Intent(context, MainActivity::class.java).setIdentifier(tag).putExtra(PLACE, place.words().toTypedArray())
        return PendingIntent.getActivity(context, 0, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    }

    private fun answers(ref: RequestRef, decision: Decision, name: Int): Notification.Action {
        val allows = decision == Decision.Allow
        val intent =
            Intent(context, AnswerReceiver::class.java)
                .setIdentifier("${Note.tagOf(ref)}/$allows")
                .putExtra(AnswerReceiver.COMPUTER, ref.computer)
                .putExtra(AnswerReceiver.REQUEST, ref.id)
                .putExtra(AnswerReceiver.ALLOWS, allows)
        val sent = PendingIntent.getBroadcast(context, 0, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        // Whoever finds the phone lying there may refuse, but not allow: for that the phone wants to be unlocked.
        return Notification.Action.Builder(null as Icon?, resources.text(name), sent).setAuthenticationRequired(allows).build()
    }

    /** That the connections are held, and what for. */
    fun staying(stay: Stay?): Notification {
        val going =
            stay?.let {
                listOfNotNull(
                    resources.counted(R.plurals.staying_waits, it.waiting).takeIf { _ -> it.waiting > 0 },
                    resources.counted(R.plurals.staying_working, it.working).takeIf { _ -> it.working > 0 },
                ).joinToString(CoreText.AND)
            }
        val there = stay?.computers.orEmpty().filter { it.second }
        val title =
            when {
                stay?.pairing == true -> resources.text(R.string.staying_pairing)
                there.isEmpty() -> resources.text(R.string.reconnecting)
                there.size == 1 && !veiled() -> resources.text(R.string.staying_connected, there[0].first)
                else -> resources.counted(R.plurals.staying_several, there.size)
            }
        val open = PendingIntent.getActivity(context, 1, Intent(context, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        return builder(Kind.Staying)
            .setContentTitle(title)
            .setContentText(going?.ifEmpty { null })
            .setContentIntent(open)
            .setOngoing(true)
            .setCategory(Notification.CATEGORY_SERVICE)
            .setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_DEFERRED)
            .build()
    }

    fun stay(stay: Stay?) = manager.notify(STAYING, staying(stay))

    companion object {
        const val PLACE = "place"
        const val STAYING = 1
        private const val NOTE = 2
        private const val SAID_MS = 6_000L

        // The text of a notification, its widest form on a tablet, and what stands beside the text: margins, icon, time, arrow.
        private const val LETTERS_SP = 15f
        private const val WIDEST_DP = 412
        private const val BESIDE_DP = 140
    }
}
