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
import dev.dkk115.coy.model.FileRef
import dev.dkk115.coy.model.HowFar
import dev.dkk115.coy.model.Parcel
import dev.dkk115.coy.model.RequestRef
import dev.dkk115.coy.model.Stage
import dev.dkk115.coy.model.Traffic
import dev.dkk115.coy.model.Turn
import dev.dkk115.coy.store.Passing
import dev.dkk115.coy.store.Reply
import dev.dkk115.coy.ui.Place
import dev.dkk115.coy.ui.files.isApp
import dev.dkk115.coy.ui.files.viewing
import dev.dkk115.coy.ui.parts.about
import dev.dkk115.coy.ui.parts.receiver
import dev.dkk115.coy.ui.parts.title
import dev.dkk115.coy.ui.parts.why
import dev.dkk115.coy.ui.parts.withoutDisguise
import dev.dkk115.coy.ui.words
import dev.dkk115.coy.words.Action
import dev.dkk115.coy.words.CoreText
import dev.dkk115.coy.words.amount
import dev.dkk115.coy.words.bytes
import dev.dkk115.coy.words.counted
import dev.dkk115.coy.words.dayAndTime
import dev.dkk115.coy.words.goesOn
import dev.dkk115.coy.words.listed
import dev.dkk115.coy.words.lostLine
import dev.dkk115.coy.words.lostTitle
import dev.dkk115.coy.words.questionWords
import dev.dkk115.coy.words.speed
import dev.dkk115.coy.words.stageWords
import dev.dkk115.coy.words.text

/** The kinds of notification, each of which the person can turn off or silence in the phone's settings. */
enum class Kind(val id: String, val title: Int, val importance: Int) {
    Requests("requests", R.string.channel_requests, NotificationManager.IMPORTANCE_HIGH),
    Questions("questions", R.string.channel_questions, NotificationManager.IMPORTANCE_HIGH),
    Ended("ended", R.string.channel_ended, NotificationManager.IMPORTANCE_DEFAULT),
    Failed("failed", R.string.channel_failed, NotificationManager.IMPORTANCE_DEFAULT),

    /** A file wants to come over mobile data. */
    Files("files", R.string.channel_files, NotificationManager.IMPORTANCE_HIGH),

    /** Files have come, or did not get through. */
    Came("came", R.string.channel_came, NotificationManager.IMPORTANCE_DEFAULT),

    /** The app is a newer one now. */
    Renewed("renewed", R.string.updates, NotificationManager.IMPORTANCE_DEFAULT),

    /** Files are on their way: as quiet as the next one, which it stands in for. */
    Passing("passing", R.string.channel_passing, NotificationManager.IMPORTANCE_LOW),

    /** That the connection is held. It makes no sound and stands below the others. */
    Staying("staying", R.string.channel_staying, NotificationManager.IMPORTANCE_LOW),
}

/** The notes as notifications of the phone. */
class Notifications(
    private val context: Context,
    /** The app has a lock: nothing is allowed past it, and with [veiled] nothing of it is told. */
    private val locked: () -> Boolean,
    private val veiled: () -> Boolean,
    private val clock: () -> Long = System::currentTimeMillis,
) : Shelf,
    FileBoard {
    private val manager = context.getSystemService(NotificationManager::class.java)
    private val resources get() = context.resources

    /** Their names are in the language of the phone, so this comes with each start. */
    fun open() = manager.createNotificationChannels(Kind.entries.map { NotificationChannel(it.id, resources.text(it.title), it.importance) })

    override fun put(note: Note, quietly: Boolean) = manager.notify(note.tag, NOTE, note.drawn(quietly))

    override fun take(tag: String) = manager.cancel(tag, NOTE)

    override fun there(): Set<String> = manager.activeNotifications.filter { it.id == NOTE }.mapNotNullTo(HashSet()) { it.tag }

    internal fun drawn(note: Note): Notification = note.drawn(quietly = false)

    private fun kind(note: Note) = when (note) {
        is Note.Asks -> if (note.request.asks.let { it is Asks.Questions || it is Asks.Command }) Kind.Questions else Kind.Requests
        is Note.Ended -> Kind.Ended
        is Note.Failed -> Kind.Failed
    }

    private fun Note.drawn(quietly: Boolean): Notification {
        val bare = bare(this)
        if (veiled()) return bare.setVisibility(Notification.VISIBILITY_PUBLIC).setOnlyAlertOnce(quietly).build()
        val from = resources.listed(listOfNotNull(session.takeIf { this is Note.Asks && it.isNotEmpty() }, computer))
        // The words are taken away when the phone is locked ([veiled]), but not by an app that was ended by then. So with a lock on the app a
        // locked phone does not show them in any case.
        val seen = if (locked()) Notification.VISIBILITY_SECRET else Notification.VISIBILITY_PRIVATE
        val whole = bare(this).setVisibility(seen).setPublicVersion(bare.build()).setOnlyAlertOnce(quietly)
        if (from.isNotEmpty()) whole.setSubText(from)
        when (this) {
            is Note.Asks -> whole.asks(this)
            is Note.Ended -> whole.says(session.ifEmpty { resources.text(R.string.note_ended) }, said?.let(::plainWords) ?: resources.text(R.string.note_ended))
            is Note.Failed -> whole.says(session.ifEmpty { resources.text(name) }, reason() ?: resources.text(name))
        }
        return whole.build()
    }

    /** One that a limit has stopped goes on by itself, or with the next press. */
    private val Note.Failed.name get() = if (why?.limit != null) R.string.note_limit else R.string.note_failed

    /** Why it failed and what to do about it. When a limit has stopped it, what the person wants to know first is when it goes on. */
    private fun Note.Failed.reason(): String? {
        val why = why ?: return null
        val now = clock()
        val goesOn = goesOnAt?.takeIf { why.limit != null }?.let { resources.goesOn(it, now, stays = true) }
        val resets = why.limit?.until?.takeIf { goesOn == null && it > now }?.let { resources.dayAndTime(it, now, stays = true) }
        val (what, how) = CoreText(resources).failure(why, resets)
        return listOfNotNull(goesOn, what, how).joinToString("\n")
    }

    /** What it is, and nothing of what is in it. */
    private fun bare(note: Note): Notification.Builder {
        val kind = kind(note)
        val what =
            when (kind) {
                Kind.Requests -> R.string.note_request
                Kind.Questions -> R.string.note_question
                Kind.Failed -> (note as Note.Failed).name
                Kind.Ended, Kind.Staying, Kind.Files, Kind.Came, Kind.Renewed, Kind.Passing -> R.string.note_ended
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

                is Asks.Command -> {
                    resources.text(asks.title)
                }

                is Asks.AtTheComputer -> {
                    resources.text(R.string.permission_request)
                }
            }
        val words =
            listOfNotNull(resources.text(R.string.decision_failed).takeIf { fate == Fate.Failed }, request.words().ifEmpty { null }, resources.why(request))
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
        is Asks.Leave -> listOfNotNull(asks.target?.let(::withoutDisguise) ?: asks.tool, asks.receiver).joinToString("\n")
        is Asks.Questions -> asks.questions.joinToString("\n") { it.text }
        is Asks.Command -> withoutDisguise(asks.question)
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

    /**
     * That the connections are held, and what for. Of a task that works alone it says how far that is. What the task is called and which step is
     * in hand are words of the person's work: they stand neither on a locked phone nor where the app has a lock.
     */
    fun staying(stay: Stay?): Notification {
        val bare = wordless(stay)
        val task = stay?.task
        if (task == null || veiled() || locked()) return bare.build()
        val words = task.far.inHand
        val far = if (words == null) task.far.said() else "${task.far.done}/${task.far.of}"
        return wordless(stay)
            .setContentTitle(task.title.ifEmpty { resources.text(R.string.new_task) })
            .setContentText(resources.listed(listOfNotNull(far, words)))
            .setVisibility(Notification.VISIBILITY_PRIVATE)
            .setPublicVersion(bare.build())
            .build()
    }

    private fun HowFar.said() = resources.text(R.string.todo_done_of, done, of)

    /** The same without a word of what is worked on. */
    private fun wordless(stay: Stay?): Notification.Builder {
        val far = stay?.task?.far
        val going =
            stay?.let {
                val facts =
                    listOfNotNull(
                        resources.counted(R.plurals.staying_waits, it.waiting).takeIf { _ -> it.waiting > 0 },
                        resources.counted(R.plurals.staying_working, it.working).takeIf { _ -> it.working > 0 },
                        far?.said(),
                    )
                resources.listed(facts)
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
        val notice =
            builder(Kind.Staying)
                .setContentTitle(title)
                .setContentText(going?.ifEmpty { null })
                .setContentIntent(open)
                .setOngoing(true)
                .setCategory(Notification.CATEGORY_SERVICE)
                .setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_DEFERRED)
        if (far != null) notice.setProgress(far.of, far.done, false)
        return notice
    }

    /** What the service shows ([staying], [files]), another way. */
    fun stay(notification: Notification) = manager.notify(STAYING, notification)

    /** The update has ended the app. A phone may open it again at once (the owner's does). Where it does not, this is the way back into it. */
    fun renewed(version: String) {
        val open = PendingIntent.getActivity(context, 1, Intent(context, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        val words = resources.text(R.string.update_done, version)
        manager.notify(RENEWED, builder(Kind.Renewed).setContentTitle(words).setContentIntent(open).setAutoCancel(true).build())
    }

    fun takeRenewed() = manager.cancel(RENEWED)

    // Files. Their names are words too, so nothing of them stands on a locked phone when the app has a lock.

    override fun put(note: FileNote, quietly: Boolean) = manager.notify(note.tag, FILE, note.drawn(quietly))

    override fun takeFile(tag: String) = manager.cancel(tag, FILE)

    override fun filesThere(): Set<String> = manager.activeNotifications.filter { it.id == FILE }.mapNotNullTo(HashSet()) { it.tag }

    internal fun drawn(note: FileNote): Notification = note.drawn(quietly = false)

    private fun FileNote.drawn(quietly: Boolean): Notification {
        val (kind, what) =
            when (this) {
                is FileNote.Asks -> Kind.Files to R.string.note_file_asks
                is FileNote.Came -> Kind.Came to R.string.note_file_came
                is FileNote.Lost -> Kind.Came to R.string.note_file_lost
                is FileNote.Paused -> Kind.Passing to R.string.files_paused
            }

        fun bare() =
            builder(kind).setContentTitle(resources.text(what)).setContentIntent(opens(Place.Files(computer), tag)).setAutoCancel(this !is FileNote.Asks)
        if (veiled()) return bare().setVisibility(Notification.VISIBILITY_PUBLIC).setOnlyAlertOnce(quietly).build()
        val seen = if (locked()) Notification.VISIBILITY_SECRET else Notification.VISIBILITY_PRIVATE
        val whole = bare().setVisibility(seen).setPublicVersion(bare().build()).setOnlyAlertOnce(quietly)
        // That holds for one that still hangs there. One that comes back is quiet as part of a group whose first would make the sound.
        if (quietly) whole.setGroup(QUIET).setGroupAlertBehavior(Notification.GROUP_ALERT_SUMMARY)
        name?.let(whole::setSubText)
        when (this) {
            is FileNote.Asks -> {
                whole.asks(this)
            }

            is FileNote.Came -> {
                whole.came(this)
            }

            is FileNote.Lost -> {
                whole.says(
                    resources.lostTitle(files),
                    files.asReversed().joinToString("\n") { resources.lostLine(it, alone = files.size == 1) },
                )
            }

            is FileNote.Paused -> {
                whole
                    .says(
                        resources.text(R.string.files_paused),
                        files.named(),
                    ).addAction(button(R.string.files_resume, tag, files, FilesReceiver.RESUME))
            }
        }
        return whole.build()
    }

    private fun List<Parcel>.named() = joinToString("\n") { withoutDisguise(it.name) }

    private fun Notification.Builder.asks(note: FileNote.Asks) {
        val question = note.question
        val words = resources.questionWords(question, note.from)
        says(words.title, listOfNotNull(resources.listed(listOf(words.what, words.size)), words.why).joinToString("\n"))
        // Past the app's lock nobody decides anything.
        if (locked()) return
// Large text leaves room for two of them. Who wants neither opens it.
        if (resources.configuration.fontScale < LARGE || !question.metered) {
            addAction(answer(if (question.comes) R.string.file_no else R.string.cancel, note, Reply.No))
        }
        if (question.metered) {
            addAction(answer(if (question.comes) R.string.file_take_wifi else R.string.file_send_wifi, note, Reply.OnWifi))
        }
        addAction(answer(if (question.comes) R.string.file_take else R.string.send, note, Reply.Now))
    }

    private fun answer(name: Int, note: FileNote.Asks, reply: Reply) = button(name, note.tag, note.question.files, reply.name, note.question.metered)

    private fun Notification.Builder.came(note: FileNote.Came) {
        val one = note.files.singleOrNull()
        if (one == null) {
            says(resources.counted(R.plurals.files_came, note.files.size), note.files.asReversed().take(LINES).named())
            return
        }
        says(withoutDisguise(one.name), resources.listed(listOfNotNull(resources.text(R.string.note_file_came), one.size?.let(resources::bytes))))
        val view = one.place?.let { viewing(it, one.name) } ?: return
        // An app is installed by the phone, and only when the person says so there.
        val open =
            PendingIntent.getActivity(
                context,
                0,
                view.setIdentifier("${note.tag}/open"),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
        if (!locked()) {
            addAction(
                Notification.Action.Builder(null as Icon?, resources.text(if (isApp(one.name)) R.string.file_install else R.string.file_open), open).build(),
            )
        }
    }

    private fun button(name: Int, tag: String, files: List<Parcel>, what: String, metered: Boolean = false): Notification.Action {
        val intent =
            Intent(context, FilesReceiver::class.java)
                .setIdentifier("$tag/$what")
                .putExtra(FilesReceiver.COMPUTERS, files.map { it.ref.computer }.toTypedArray())
                .putExtra(FilesReceiver.IDS, files.map { it.ref.id }.toTypedArray())
                .putExtra(FilesReceiver.WHAT, what)
                .putExtra(FilesReceiver.METERED, metered)
        val sent = PendingIntent.getBroadcast(context, 0, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        return Notification.Action.Builder(null as Icon?, resources.text(name), sent).build()
    }

    /** One for all files that are on their way, in place of [staying]; null while none is. Those that are paused are not. [there]: a computer is. */
    fun files(passing: Passing, steady: Map<FileRef, Long>, there: Boolean): Notification? {
        val going = passing.traffic.flatMap { it.files }.filter { it.stage != Stage.Paused && passing.turn(it) != Turn.AwaitsWifi }
        if (going.isEmpty() && passing.ready.isEmpty()) return null
        val whole = builder(Kind.Passing).setOngoing(true).setShowWhen(false).setCategory(Notification.CATEGORY_PROGRESS)
        // Between the moment in which the phone locks and the one in which this is written anew it still has the name of the file.
        if (locked()) whole.setVisibility(if (veiled()) Notification.VISIBILITY_PUBLIC else Notification.VISIBILITY_SECRET)
        val at = passing.traffic.singleOrNull()?.computer?.let(Place::Files)
        whole.setContentIntent(opens(at ?: Place.Home, "passing"))
        // A small file is there before anybody has read that it comes.
        whole.setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_DEFERRED)
        if (going.isEmpty()) return whole.setContentTitle(resources.text(R.string.files_preparing)).setProgress(0, 0, true).build()
        val traffic = Traffic("", going)
        val name = going.singleOrNull()?.name?.let(::withoutDisguise) ?: resources.counted(R.plurals.files, going.size)
        val title =
            resources.text(
                when {
                    going.all { it.comes } -> R.string.files_coming
                    going.none { it.comes } -> R.string.files_going
                    else -> R.string.files_passing
                },
            )
        val moves = traffic.stage == Stage.Moving
        val speed = going.mapNotNull { steady[it.ref] }.takeIf { it.isNotEmpty() && it.size == going.count { file -> file.stage == Stage.Moving } }?.sum()
        val state = if (moves) resources.amount(traffic.held, traffic.size) else resources.stageWords(traffic.stage, going.all { it.comes }, there)
        whole.setContentTitle(if (veiled()) title else name)
        whole.setContentText(resources.listed(listOfNotNull(title.takeIf { !veiled() }, state, speed?.let { resources.speed(it) })))
        val size = traffic.size
        whole.setProgress(PARTS, if (size == null || size == 0L) 0 else (traffic.held * PARTS / size).toInt(), size == null || !moves)
        if (!locked()) whole.addAction(button(R.string.files_pause, "passing", going.take(AT_MOST), FilesReceiver.PAUSE))
        return whole.build()
    }

    companion object {
        const val PLACE = "place"
        const val STAYING = 1
        private const val NOTE = 2
        private const val FILE = 3
        private const val RENEWED = 4
        private const val PARTS = 1_000
        private const val QUIET = "quiet"
        private const val LINES = 6
        private const val LARGE = 1.4f

        /** An intent has room for the names of so many files. */
        private const val AT_MOST = 1_000
        private const val SAID_MS = 6_000L

        // The text of a notification, its widest form on a tablet, and what stands beside the text: margins, icon, time, arrow.
        private const val LETTERS_SP = 15f
        private const val WIDEST_DP = 412
        private const val BESIDE_DP = 140
    }
}
