package dev.dkk115.coy

import android.app.Application
import android.app.Notification
import android.content.ClipData
import android.net.ConnectivityManager
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.text.format.DateFormat
import android.util.Log
import androidx.core.content.edit
import dev.dkk115.coy.core.Book
import dev.dkk115.coy.core.CallbackThreads
import dev.dkk115.coy.core.Cores
import dev.dkk115.coy.core.FileDesk
import dev.dkk115.coy.core.Handed
import dev.dkk115.coy.core.LocalNetwork
import dev.dkk115.coy.core.NetworkNews
import dev.dkk115.coy.core.OwnNetworks
import dev.dkk115.coy.core.Pairer
import dev.dkk115.coy.core.Pairing
import dev.dkk115.coy.core.PhoneFailure
import dev.dkk115.coy.core.PhoneKey
import dev.dkk115.coy.core.RustBook
import dev.dkk115.coy.core.SharedFolder
import dev.dkk115.coy.core.Sources
import dev.dkk115.coy.core.fileIn
import dev.dkk115.coy.core.netOf
import dev.dkk115.coy.core.phoneSettings
import dev.dkk115.coy.dev.DevDoor
import dev.dkk115.coy.model.FileAt
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.Net
import dev.dkk115.coy.model.Stage
import dev.dkk115.coy.store.Attaching
import dev.dkk115.coy.store.Attachments
import dev.dkk115.coy.store.Computers
import dev.dkk115.coy.store.Destination
import dev.dkk115.coy.store.Drafts
import dev.dkk115.coy.store.Finder
import dev.dkk115.coy.store.Gate
import dev.dkk115.coy.store.LastTalks
import dev.dkk115.coy.store.Lock
import dev.dkk115.coy.store.Looks
import dev.dkk115.coy.store.Models
import dev.dkk115.coy.store.Outbox
import dev.dkk115.coy.store.PhoneGate
import dev.dkk115.coy.store.Porter
import dev.dkk115.coy.store.PutAway
import dev.dkk115.coy.store.Remembered
import dev.dkk115.coy.store.giveBack
import dev.dkk115.coy.telling.Awake
import dev.dkk115.coy.telling.FileTeller
import dev.dkk115.coy.telling.GIVE_UP_MS
import dev.dkk115.coy.telling.Looking
import dev.dkk115.coy.telling.Notifications
import dev.dkk115.coy.telling.PhoneLock
import dev.dkk115.coy.telling.Stay
import dev.dkk115.coy.telling.StayService
import dev.dkk115.coy.telling.Teller
import dev.dkk115.coy.telling.WifiJob
import dev.dkk115.coy.telling.fileWorkOf
import dev.dkk115.coy.telling.stayFor
import dev.dkk115.coy.telling.veil
import dev.dkk115.coy.ui.Place
import dev.dkk115.coy.ui.page.Kept
import dev.dkk115.coy.ui.parts.Shots
import dev.dkk115.coy.ui.reader.Reader
import dev.dkk115.coy.ui.reader.Readers
import dev.dkk115.coy.ui.settings.Configs
import dev.dkk115.coy.ui.smallPicture
import dev.dkk115.coy.update.Source
import dev.dkk115.coy.update.Updates
import dev.dkk115.coy.words.in24Hours
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import java.util.UUID
import kotlin.time.Duration.Companion.minutes

/** What lives as long as the app does: the connections, and what the person has typed and sent. */
open class CoyApp : Application() {
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val note = { words: String -> Unit.also { Log.w("Coy", words) } }
    val network by lazy { LocalNetwork(this) }
    private val passed by lazy { getSharedPreferences("files", MODE_PRIVATE) }
    protected open fun now() = System.currentTimeMillis()
    protected open fun uuid(): UUID = UUID.randomUUID()

    val sources by lazy { Sources(this, filesDir.resolve("outgoing")) }

    /** Where files land: a folder that the person has chosen, or `Download/Coy`. */
    val landing by lazy { MutableStateFlow(passed.getString(FOLDER, null)?.let(Uri::parse)) }
    private val desk by lazy { scope.async(Dispatchers.IO) { desk() } }
    val cores by lazy { Cores(scope, note, { network.allowed.value }, desk, disk) }

    /** Where files are looked for that the library has to read first. A test has it read them at once. */
    protected open val disk: CoroutineDispatcher get() = Dispatchers.IO

    /** Where the answers of a side chat are made ready to be drawn. A test has it done at once. */
    open val making: CoroutineDispatcher get() = Dispatchers.Default
    private val net by lazy { MutableStateFlow(netNow()) }
    val ownNetworks by lazy { OwnNetworks(this, scope) }

    /** What the way to the computers costs. Over a cable or the phone's hotspot it is nothing, also while the phone itself is on mobile data. */
    private val toComputers by lazy {
        combine(net, cores.computers) { net, all ->
            val there = all.map { it.link }.filterIsInstance<Link.Online>()
            if (there.isNotEmpty() && there.all { it.from.near }) Net.Free else net
        }.stateIn(scope, SharingStarted.Eagerly, net.value)
    }
    val porter: Porter by lazy {
        Porter(cores, sources, passed, toComputers, scope, { computers.started() }, onLost = { computer, files -> fileTeller.lost(computer, files) })
    }
    private val connections by lazy { book() }
    val computers by lazy {
        Computers(connections, cores, getSharedPreferences("computers", MODE_PRIVATE), scope, Remembered(filesDir.resolve("known")), note, ::now)
    }
    val pairer by lazy { Pairer(connections, scope, { network.allowed.value }, note, computers::paired) }
    val configs by lazy { Configs(scope, cores) }
    internal val readers by lazy { Readers { Reader(it, cores, scope, making) } }
    internal val kept by lazy { Kept(getSharedPreferences("pages", MODE_PRIVATE)) }
    val putAway by lazy { PutAway(cores, scope) }
    val finder by lazy { Finder(cores, scope) }
    val models by lazy { Models(getSharedPreferences("models", MODE_PRIVATE), cores, scope) }
    val drafts by lazy { Drafts(filesDir.resolve("drafts"), scope) }
    val outbox by lazy { Outbox(filesDir.resolve("outbox.json"), cores, scope, now = ::now, porter = porter, uuid = ::uuid) }
    private val attachments by lazy { Attachments(filesDir, contentResolver, cores, porter, outbox, scope, uuid = ::uuid) }
    val attaching: Attaching by lazy { attachments }

    /** Pictures as small as they are shown. A test has them read at once. */
    open val shots by lazy { Shots(fetch = { smallPicture(it) }) }
    val lastTalks by lazy { LastTalks(getSharedPreferences("talks", MODE_PRIVATE), ::now) }
    val looks by lazy { Looks(this) }
    open val updates by lazy {
        Updates(
            this,
            scope,
            inSight = { inSight.value },
            keep = {
                computers.keep()
                attachments.keep() && porter.keep() && drafts.keep()
            },
            source = DevDoor.releases(this)?.let(::Source) ?: Source(),
        )
    }
    val gate by lazy { gate() }
    val lock by lazy { Lock(getSharedPreferences("lock", MODE_PRIVATE), gate::there) }

    /** The file of a computer that an address names; null for one that leads elsewhere. The tests have one without the Rust library. */
    open fun fileAt(url: String): FileAt? = fileIn(url)

    /** The tests have one without the Rust library. */
    protected open fun book(): Book = RustBook.of(this, PhoneKey()) { phoneSettings(this, BuildConfig.VERSION_NAME) }

    /** Null when the files cannot be kept: then none pass, and everything else goes on. */
    protected open fun desk(): FileDesk? = try {
        CallbackThreads.keep()
        FileDesk.open(filesDir.resolve("files").path, SharedFolder(this, { landing.value }, sources))
    } catch (failure: PhoneFailure) {
        note("no files: $failure")
        null
    }

    /** What the person looks at; null while the app is not in sight or is locked. */
    val looking = MutableStateFlow<Looking?>(null)

    /** The app is in front, locked or not. */
    private val inSight = MutableStateFlow(false)

    /** Where a notification leads, until the app has gone there. */
    val going = MutableStateFlow<Place?>(null)

    private val staying by lazy { getSharedPreferences("staying", MODE_PRIVATE) }
    private val always by lazy { MutableStateFlow(staying.getBoolean("always", false)) }

    /** The person wants to stay connected, whether anything goes on or not. */
    val keepsConnected: StateFlow<Boolean> get() = always

    val veiled by lazy { veil(lock.on, PhoneLock(this).closed, scope) }
    val notifications by lazy { Notifications(this, { lock.on.value }, { veiled.value }) }
    val teller by lazy { Teller(cores, notifications, looking, veiled, scope) }
    val fileTeller: FileTeller by lazy { FileTeller(cores.computers, porter.passing, notifications, looking, veiled, scope) }
    private val awake by lazy { Awake(this) }

    /** What the connections are held for while the app is not in sight. */
    val stay: StateFlow<Stay?> by lazy {
        combine(
            combine(cores.computers, cores.fates, outbox.all, pairer.state, porter.passing) { _, _, _, _, _ -> },
            combine(always, inSight, minutes(), ::Triple),
        ) { _, _ -> stayNow() }
            .stateIn(scope, SharingStarted.Eagerly, null)
    }

    /** A computer that has been away for some time is not waited for any more, and nothing but the clock says so. */
    private fun minutes() = flow {
        while (true) {
            emit(Unit)
            delay(1.minutes)
        }
    }

    private fun stayNow() = stayFor(
        cores.computers.value,
        outbox.all.value,
        deciding = cores.isDeciding(GIVE_UP_MS),
        pairing = pairer.state.value.let { it is Pairing.Comparing || it is Pairing.Reaching },
        always.value,
        inSight.value,
        System.currentTimeMillis(),
        porter.passing.value.let { fileWorkOf(it, porter.borrows(it), porter.telling(GIVE_UP_MS)) },
    )

    /** What the phone shows for as long as the app is held: the files, while some are on their way, else what else it is for. */
    fun stayingNotification(): Notification {
        val there = cores.computers.value.any { it.there }
        return notifications.files(porter.passing.value, porter.steady.value, there) ?: notifications.staying(stay.value)
    }

    fun keepConnected(on: Boolean) {
        always.value = on
        staying.edit { putBoolean("always", on) }
        stayConnected()
    }

    /** Starts to hold the connections when there is something to hold them for. The service ends by itself. */
    fun stayConnected() {
        if (stayNow() != null) StayService.start(this)
    }

    /**
     * Files that another app shares, or that were picked in a conversation, and what the person says about them. [metered]: they were told that
     * it goes over mobile data.
     */
    fun send(to: Destination, files: List<Uri>, names: Map<Uri, Handed>, words: String, share: Boolean, metered: Boolean) {
        // Before the sheet is closed, with which the right to read them ends.
        if (share) files.chunked(AT_A_TIME).forEach { StayService.start(this, clipOf(it)) }
        attachments.send(to, files, names, words, share, metered)
    }

    /** The person gives up what is still got ready to go to [computer]. No message that is being written speaks of it any more. */
    fun giveUpReadying(computer: String) = attachments.drop(porter.giveUpReadying(computer))

    private fun clipOf(files: List<Uri>) = ClipData.newRawUri(null, files[0]).apply { files.drop(1).forEach { addItem(ClipData.Item(it)) } }

    fun landIn(folder: Uri?) {
        landing.value = folder
        passed.edit { putString(FOLDER, folder?.toString()) }
    }

    /** How many screens of the app can be seen: the sheet for a share may stand over the app itself. */
    private var screens = 0

    fun came() {
        screens++
        inSight.value = true
        lock.back()
        network.look()
        cores.wake()
        notifications.takeRenewed()
        updates.returned()
        updates.seen()
    }

    /** From here on the phone may end the app without another word, or put it to sleep. */
    fun went() {
        drafts.keep()
        computers.keep()
        if (--screens > 0) return
        lock.left()
        inSight.value = false
        stayConnected()
    }

    protected open fun gate(): Gate = PhoneGate(this)

    /** Forgets a computer and everything that is on this phone because of it. */
    fun remove(computer: String) {
        porter.forget(computer)
        computers.remove(computer)
        kept.forget(computer)
        configs.forget(computer)
        models.forget(computer)
        drafts.forget(computer)
        outbox.forget(computer)
        attachments.forget(computer)
    }

    override fun onCreate() {
        super.onCreate()
        in24Hours = { DateFormat.is24HourFormat(this) }
        cores.onSideRefused = { ref, question -> scope.launch { drafts.sideChat(ref).giveBack(question) } }
        cores.onGivenBack = { ref, text -> scope.launch { drafts.giveBack(ref, text) } }
        notifications.open()
        computers.start()
        teller.start()
        attachments
        porter.start()
        fileTeller.start()
        scope.launch { porter.passing.map { it.wantsWifi }.distinctUntilChanged().collect { WifiJob.plan(this@CoyApp, it) } }
        scope.launch {
            porter.passing.map { all -> all.moving.any { it.stage == Stage.Moving } }.distinctUntilChanged().collectLatest { moves ->
                while (moves) {
                    awake.hold()
                    delay(Awake.LEASE_MS / 2)
                }
                awake.release()
            }
        }
        DevDoor.connect(this)
        scope.launch {
            network.allowed.collect { yes ->
                cores.wake()
                if (yes) pairer.networkAllowed()
            }
        }
        followNetwork()
    }

    /** A connection over a network that is gone looks alive for a while. The system knows first. */
    private fun followNetwork() {
        val news =
            NetworkNews(
                told = {
                    net.value = it
                    porter.heed()
                },
                changed = {
                    cores.networkChanged()
                    ownNetworks.lookSoon()
                },
                reaches = cores::wake,
            )
        scope.launch { ownNetworks.all.collect(cores::ownNetworks) }
        scope.launch { toComputers.collect { porter.heed() } }
        ownNetworks.follow()
        getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(news, Handler(Looper.getMainLooper()))
    }

    private fun netNow() = getSystemService(ConnectivityManager::class.java).let { netOf(it.getNetworkCapabilities(it.activeNetwork)) }

    private companion object {
        const val FOLDER = "folder"

        /** What the phone hands over with one start has to fit into a megabyte. */
        const val AT_A_TIME = 500
    }
}
