package dev.dkk115.coy.model

/**
 * A computer that Coy runs on, as it was last heard of. What is on it stays as it was while it is away, so that it can still be read.
 *
 * A session belongs to one computer and its name says nothing without it: [SessionRef] holds both.
 */
data class Computer(
    val id: String,
    val name: String,
    val link: Link = Link.Connecting(),
    /** When it was last there (epoch ms); null when it is there now, or when nobody remembers. */
    val lastThere: Long? = null,
    /** The most recent first. */
    val sessions: List<Session> = emptyList(),
    /** It has told its sessions, so that no sessions means that there are none. */
    val known: Boolean = false,
    /** It has older sessions that were not read yet. */
    val more: Boolean = false,
    /** What waits for the person, the oldest first. */
    val requests: List<Request> = emptyList(),
    /** It has side chats, as far as is known: one that is too old says so when the first is to be read. */
    val sideChat: Boolean = true,
    /** False once this version of the computer said it has no hook switches. */
    val hooks: Boolean = true,
    /** Its versions, as it told of them last; null where it tells nothing. */
    val update: ComputerUpdate? = null,
    /** Since when (epoch ms) it tells nothing of them any more: the Coy there has ended, or starts again. */
    val untoldSince: Long? = null,
) {
    val there: Boolean get() = link is Link.Online

    val from: From get() = (link as? Link.Online)?.from ?: From.Home

    /** The requests that an answer can still reach: nothing gets to a computer that is not tried any more. */
    val answerable: List<Request> get() = if (link is Link.Ended) emptyList() else requests
}

/** How the connection to a computer stands. */
sealed interface Link {
    /** The first connection is being made; [tries] have failed. */
    data class Connecting(val tries: Int = 0, val trouble: Trouble? = null) : Link

    /** [version]: Coy's, on the computer. [from]: where the phone is, as seen from there. */
    data class Online(val version: String, val from: From = From.Home) : Link

    data class Reconnecting(val tries: Int = 0, val trouble: Trouble? = null) : Link

    /** It does not try any more. */
    data class Ended(val why: End) : Link
}

enum class From {
    Home,
    Outside,
    Vpn,

    /** In a network that this phone makes: over USB, or as a hotspot. */
    Cable,
    Hotspot,
    ;

    /** Nothing goes over the phone's own connection, whatever that costs. */
    val near get() = this == Cable || this == Hotspot
}

/** Why the last try failed, as far as the person can do something about it. */
enum class Trouble {
    /** The phone itself has no network. */
    NoNetwork,

    /** The phone does not let the app speak to the computers of its network. */
    LocalNetwork,

    /** Nobody answered at any address of the computer. */
    Unreachable,

    /** The phone's key is out of order for the moment. */
    Key,

    Other,
}

/** Why a computer is not connected to any more. */
sealed interface End {
    /** The person removed this phone at the computer. */
    data object Removed : End

    /** The computer's Coy does not speak to an app this old. */
    data object AppTooOld : End

    /** The app does not speak to a Coy this old; [version] is what the computer runs. */
    data class ComputerTooOld(val version: String) : End

    /** Both have to be the same version: over the way that developers use. */
    data class OtherVersion(val computer: String, val app: String) : End

    /** The key by which it knew this phone is lost. */
    data object KeyGone : End

    /** The phone's key was out of order when the connection was to be made. */
    data object KeyBusy : End

    data object Closed : End

    data object Failed : End
}

data class SessionRef(val computer: String, val session: String)

data class Session(
    val ref: SessionRef,
    /** What the core calls it, or the beginning of its first message until it has a name. */
    val title: String,
    /** The beginning of its first message; empty when that is the title already. */
    val begins: String,
    val folder: String?,
    val activeAt: Long,
    val working: Boolean,
    val waitsFor: WaitsFor?,
    /** The last thing the agent said, when it was read here and nothing has happened since. */
    val said: String? = null,
    /** What it does now, when its conversation is followed. */
    val doing: Doing? = null,
    /** How far it is with its steps, while it works and where that is told. */
    val far: HowFar? = null,
    /** A limit has stopped it, and this is when the computer goes on with it by itself. */
    val goesOnAt: Long? = null,
)

enum class WaitsFor { Approval, Answer }

/** What a running turn does. */
data class Doing(
    val what: Work,
    /** When it began (epoch ms), moved on by the time it waited for the person. */
    val since: Long,
    /** Since when it waits for the person. */
    val waitingSince: Long? = null,
) {
    /** How long it has worked by [now]: the time it waits for the person is none of it. */
    fun workedMs(now: Long): Long = ((waitingSince ?: now) - since).coerceAtLeast(0)
}

enum class Work {
    Thinking,
    StillThinking,
    Working,
    Compacting,
    RateLimited,
    Overloaded,
    ServerError,
    SignInRefused,
    SafetyRefused,
    NoAnswerYet,
    Stalled,
    Reconnecting,
    LocalSpeed,
    LocalReady,
    LocalAnswer,
    LocalLoad,
}

/** The name of the folder that a path ends in: a person knows the project by it. */
fun folderName(path: String): String = path.trimEnd('/', '\\').substringAfterLast('/').substringAfterLast('\\').ifEmpty { path }
