package dev.dkk115.coy.model

/** What the Coy on a computer knows of its versions, and what can be asked of it from here (docs/adr/0058). */
data class ComputerUpdate(
    val running: String,
    val stand: Stand,
    /** The version that [stand] is about. */
    val version: String? = null,
    /** Of a download. */
    val percent: Int? = null,
    /** It restarts by itself once [waitsFor] has ended, or once the download is there. */
    val restarts: Boolean = false,
    val waitsFor: WaitsFor? = null,
    /** What a restart now would stop. */
    val tasks: Int = 0,
    val commands: Int = 0,
    /** When GitHub last answered the computer (epoch ms). */
    val checkedAt: Long? = null,
    val trouble: Trouble? = null,
    val acts: Set<Act> = emptySet(),
) {
    enum class Stand { Newest, Unchecked, Off, Looking, Offered, Downloading, Installing, Ready, NeedsRights, ByHand, Unproven, NoRelease, Unknown }

    enum class WaitsFor { Core, Tasks, Answer, Commands, Keys, Files }

    enum class Trouble { Offline, NoRoom, Refused }

    enum class Act { Check, Update, Restart, RestartNow, Stop }

    /** There is a version that the computer does not run yet. */
    val news: String?
        get() =
            version?.takeIf {
                when (stand) {
                    Stand.Offered, Stand.Downloading, Stand.Installing, Stand.Ready, Stand.NeedsRights, Stand.ByHand, Stand.Unproven -> true
                    Stand.Newest, Stand.Unchecked, Stand.Off, Stand.Looking, Stand.NoRelease, Stand.Unknown -> false
                }
            }
}
