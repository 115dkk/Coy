package dev.dkk115.coy.model

/** A file, or a piece of work, and what is with it. */
data class Named(val name: Say, val tag: Say?)

/** What a person is told: one line, why it is so, and what it is about. */
data class Told(val line: Say, val why: Say? = null, val about: List<Named> = emptyList())

/** The way back that a person chooses. The computer wants it as it came with the question. */
sealed interface Back {
    data class Undo(val position: String, val token: String, val files: Boolean) : Back

    data class ConversationOnly(val position: String) : Back
}

data class WayBack(val label: Say, val back: Back)

/** What going back to a message would take along. */
sealed interface GoingBack {
    /** [files]: those that were changed since the message. [ends]: what else ends with it. [notes]: what to know before choosing. */
    data class Ask(val files: List<Named>, val ends: List<Named>, val notes: List<Say>, val ways: List<WayBack>) : GoingBack

    data class Refused(val told: Told) : GoingBack
}

/** A message that comes back for the field. [bytes] of a file are null where it cannot be sent again from here. */
class ReturnedFile(val name: String, val mime: String, val bytes: ByteArray?)

class Returned(val text: String, val files: List<ReturnedFile>)

/** What came of going back. [changed]: nothing was done, for the conversation has gone on meanwhile, and this is the question now. */
class WentBack(val prompt: Returned?, val left: Told?, val changed: GoingBack?)

/** An undo that the computer still has to do with. [waits]: it goes on, or is given up, when the person says so. */
data class PendingUndo(val operation: String, val waits: Boolean, val told: Told?)

sealed interface Branch {
    /** [prompt]: the message that it goes on from. After an answer there is none. */
    class Opened(val session: SessionRef, val prompt: Returned?) : Branch

    data class Refused(val told: Told) : Branch
}
