package dev.dkk115.coy.model

/** What came of asking a computer for a page of its settings, or of changing something on it. */
sealed interface SettingsAnswer {
    data class There(val page: SettingsPage) : SettingsAnswer

    /** Coy on the computer has no such settings for a phone. */
    data object OldComputer : SettingsAnswer

    /** What it was about is no longer there. */
    data object Gone : SettingsAnswer

    data class Refused(val why: Say) : SettingsAnswer

    /** There is no answer. [sure]: nothing was changed. [away]: the connection has ended. */
    data class Failed(val sure: Boolean, val away: Boolean) : SettingsAnswer
}
