package dev.dkk115.coy.update

import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.Uri
import android.provider.Settings
import androidx.core.content.edit
import dev.dkk115.coy.BuildConfig
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException

enum class Unknown { Offline, Limited, Unreadable }

enum class Trouble { Offline, Damaged, NoRoom, OtherKey, Incompatible, Refused }

sealed interface Update {
    data object Unasked : Update
    data object Asking : Update
    data object Newest : Update
    data class Unread(val why: Unknown) : Update
    data class Found(val offer: Offer, val trouble: Trouble? = null) : Update
    data class Fetching(val offer: Offer, val come: Long) : Update
    data class NeedsLeave(val offer: Offer) : Update
    data class Ready(val offer: Offer) : Update
    data class Installing(val offer: Offer) : Update
}

internal fun interface Clock {
    fun now(): Long
}

/** Calls from the screens and the installer meet on the app's main thread. A download belongs to the app, not to a screen. */
class Updates internal constructor(
    private val context: Context,
    private val scope: CoroutineScope,
    private val inSight: () -> Boolean,
    private val keep: suspend () -> Boolean,
    private val source: Source = Source(),
    private val packages: Packages = PhonePackages(context),
    private val installer: Installer = PhoneInstaller(context),
    private val room: Room = PhoneRoom(context),
    private val clock: Clock = Clock(System::currentTimeMillis),
    private val version: String = BuildConfig.VERSION_NAME,
    private val disk: CoroutineDispatcher = Dispatchers.IO,
) {
    private val installed = requireNotNull(Version.read(version))
    val possible = !BuildConfig.DEBUG || source.standIn
    private val folder = context.filesDir.resolve("update")
    private val kept = context.getSharedPreferences("updates", Context.MODE_PRIVATE)
    private val last = MutableStateFlow(kept.getLong("asked", -1).takeIf { it >= 0 })
    private val automatic = MutableStateFlow(kept.getBoolean("looks", true))
    private val arrival = MutableStateFlow(kept.getString("arrived", null)?.takeIf { it == version })
    private var offer = kept.getString("offer", null)?.let { remembered(it, installed, source) }
    private val current = MutableStateFlow(before())
    val state: StateFlow<Update> = current
    val asked: StateFlow<Long?> = last
    val looks: StateFlow<Boolean> = automatic
    val arrived: StateFlow<String?> = arrival
    private var session: Int? = null
    private var download: Job? = null
    private var question: Job? = null

    /** How things stood when the app was last there. The phone may end it while the person gives the leave in the settings. */
    private fun before(): Update {
        val one = offer ?: return if (last.value == null) Update.Unasked else Update.Newest
        val waits = clock.now() - kept.getLong("leave", Long.MIN_VALUE / 2) in 0 until HOUR
        return if (waits) Update.NeedsLeave(one) else Update.Found(one)
    }

    private fun apk(one: Offer) = folder.resolve("coy-phone-${one.version}.apk")

    private fun tidy(one: Offer?) {
        val wanted = one?.let(::apk)
        folder.listFiles()?.filter { it != wanted && it.isFile }?.forEach(File::delete)
    }

    // A whole file after a restart is no proof that the previous process got as far as checking it.
    private val restored =
        scope.launch {
            val one = offer
            val result =
                withContext(disk) {
                    installer.clean()
                    tidy(one)
                    if (one == null || apk(one).length() < one.size) return@withContext null
                    try {
                        checkApk(apk(one), one, packages)
                        Update.Ready(one)
                    } catch (failure: Failed) {
                        Update.Found(one, failure.why)
                    } catch (_: Exception) {
                        Update.Found(one, Trouble.Refused)
                    }
                }
            if (one == offer && result != null && current.value is Update.Found) current.value = result
        }

    init {
        kept.edit {
            if (offer == null) remove("offer")
            if (arrival.value == null) remove("arrived")
            // A callback can start the new process before MY_PACKAGE_REPLACED. Leave the matching receipt for that broadcast.
            if (kept.getString("pressed", null) != version) remove("pressed")
        }
    }

    fun looks(on: Boolean) {
        automatic.value = on
        kept.edit { putBoolean("looks", on) }
    }

    fun seen() {
        if (!possible || !looks.value) return
        val failure = kept.getLong("failed", -1)
        val at = if (failure >= 0) failure else last.value
        val wait = if (failure >= 0) HOUR else 24 * HOUR
        if (at == null || clock.now() - at !in 0 until wait) ask(quiet = true)
    }

    fun ask() = ask(quiet = false)

    private fun ask(quiet: Boolean) {
        if (!possible || question?.isActive == true || download?.isCompleted == false) return
        if (current.value is Update.Installing || current.value is Update.NeedsLeave) return
        question =
            scope.launch {
                try {
                    restored.join()
                    val before = current.value
                    if (offer == null && !quiet) current.value = Update.Asking
                    val next = withContext(disk) { source.ask(installed) }
                    val now = clock.now()
                    last.value = now
                    kept.edit { putLong("asked", now).remove("failed") }
                    val previous = offer
                    if (next != null && (previous == null || Version.read(next.version)!! > Version.read(previous.version)!!)) {
                        offer = next
                        kept.edit { putString("offer", next.record()) }
                        current.value = Update.Found(next)
                        withContext(disk) { tidy(next) }
                    } else {
                        current.value = if (previous == null) Update.Newest else before
                    }
                } catch (failure: Unanswered) {
                    ensureActive()
                    kept.edit { putLong("failed", clock.now()) }
                    if (!quiet && offer == null) current.value = Update.Unread(failure.why)
                }
            }
    }

    fun leave() = Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.fromParts("package", context.packageName, null))

    fun returned() {
        if (current.value is Update.NeedsLeave && packages.allowed()) take()
    }

    fun take() {
        val one = offer ?: return
        if (!possible || download?.isCompleted == false || current.value is Update.Installing) return
        // A press is for this version, not for a newer one an automatic check may be finding just now.
        question?.cancel()
        if (!packages.allowed()) {
            kept.edit { putLong("leave", clock.now()) }
            current.value = Update.NeedsLeave(one)
            return
        }
        kept.edit { remove("leave") }
        val file = apk(one)
        download =
            scope.launch(start = CoroutineStart.LAZY) {
                try {
                    restored.join()
                    current.value = Update.Fetching(one, file.length())
                    withContext(disk) {
                        if (!folder.isDirectory && !folder.mkdirs()) throw Failed(Trouble.NoRoom)
                        source.fetch(one, file, room) { current.value = Update.Fetching(one, it) }
                        ensureActive()
                        checkApk(file, one, packages)
                    }
                    if (!inSight()) {
                        rest(Update.Ready(one))
                        return@launch
                    }
                    current.value = Update.Installing(one)
                    val id = withContext(disk) { installer.stage(file) }
                    session = id
                    if (!keep()) throw Failed(Trouble.NoRoom)
                    // The old process may never hear the answer. The new one compares this receipt with its own version.
                    if (!withContext(disk) { kept.edit().putString("pressed", one.version).commit() }) throw Failed(Trouble.NoRoom)
                    if (!inSight()) {
                        abandon()
                        rest(Update.Ready(one))
                        return@launch
                    }
                    installer.commit(id)
                } catch (cancelled: CancellationException) {
                    rest(Update.Found(one))
                    throw cancelled
                } catch (failure: Exception) {
                    if (download?.isCancelled == true) {
                        rest(Update.Found(one))
                        return@launch
                    }
                    abandon()
                    val why =
                        when {
                            failure is Failed -> failure.why
                            failure is IOException && failure.noRoom() -> Trouble.NoRoom
                            else -> Trouble.Refused
                        }
                    rest(Update.Found(one, why))
                }
            }
        download?.start()
    }

    /** The download ends with this. Whoever sees it may press again at once, before the job has returned. */
    private fun rest(at: Update) {
        download = null
        current.value = at
    }

    /** Ends the download, or the wait for the leave to install. */
    fun stop() {
        val now = current.value
        if (now is Update.NeedsLeave) {
            kept.edit { remove("leave") }
            current.value = Update.Found(now.offer)
        }
        if (now !is Update.Fetching) return
        download?.cancel()
        val interrupt = source.interrupt() ?: return
        scope.launch(disk) { interrupt() }
    }

    private fun abandon() {
        val id = session
        session = null
        kept.edit { remove("pressed") }
        if (id != null) installer.abandon(id)
    }

    internal fun answer(id: Int, status: Int, question: Intent?) {
        if (session != id) return
        val one = offer ?: return
        if (status == PackageInstaller.STATUS_SUCCESS) {
            session = null
            return
        }
        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION && inSight() && question != null) {
            if (runCatching { installer.show(question) }.isSuccess) return
        }
        abandon()
        current.value =
            when (status) {
                PackageInstaller.STATUS_PENDING_USER_ACTION, PackageInstaller.STATUS_FAILURE_ABORTED -> Update.Ready(one)
                PackageInstaller.STATUS_FAILURE_CONFLICT -> Update.Found(one, Trouble.OtherKey)
                PackageInstaller.STATUS_FAILURE_INCOMPATIBLE, PackageInstaller.STATUS_FAILURE_INVALID -> Update.Found(one, Trouble.Incompatible)
                PackageInstaller.STATUS_FAILURE_STORAGE -> Update.Found(one, Trouble.NoRoom)
                else -> Update.Found(one, Trouble.Refused)
            }
    }

    fun replaced(): String? {
        val pressed = kept.getString("pressed", null)?.takeIf { it == version }
        kept.edit(commit = true) {
            remove("pressed")
            putString("arrived", pressed)
        }
        arrival.value = pressed
        tidy(offer)
        return pressed
    }

    fun arrivalSeen() {
        arrival.value = null
        kept.edit { remove("arrived") }
    }

    private companion object {
        const val HOUR = 3_600_000L
    }
}
