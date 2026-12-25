package dev.dkk115.coy.model

data class RequestRef(val computer: String, val id: String)

/** Something that waits for the person: leave for a call, or questions of an agent. */
data class Request(
    val ref: RequestRef,
    val session: SessionRef,
    val asks: Asks,
    /** Why it is asked, in the words of the agent or of the rule that asks. */
    val reason: String?,
    val folder: String?,
    val askedAt: Long,
    /** When it lapses. */
    val until: Long?,
)

sealed interface Asks {
    /**
     * [target] is what the tool would do: the command, the file. [lasting]: how long an allowance can hold beyond this once. [phone]: what the
     * phone is called that the files of [target] are for.
     */
    data class Leave(val tool: String, val target: String?, val lasting: Lasting?, val change: Change? = null, val phone: String? = null) : Asks

    data class Questions(val questions: List<Question>) : Asks

    /** It can be allowed at the computer alone, and refused from here. */
    data class AtTheComputer(val what: Handing, val word: String = "") : Asks
}

/** What only somebody at the computer can do. [Other] has a word of the core's. */
enum class Handing { Secret, Takeover, Other }

/** What an edit would do to a file, or to several. [cut]: there is more of it than is told. */
data class Change(val path: String, val parts: List<ChangedPart>, val cut: Boolean) {
    val added: Int = parts.sumOf { part -> part.lines.count { it.kind == LineKind.Added } }
    val removed: Int = parts.sumOf { part -> part.lines.count { it.kind == LineKind.Removed } }
}

/** [numbered]: the numbers of the lines are those in the file. */
data class ChangedPart(val path: String, val numbered: Boolean, val lines: List<ChangedLine>)

/** [number]: where it stands once the change is made, or stood before when it goes. */
data class ChangedLine(val kind: LineKind, val number: Int?, val text: String)

enum class LineKind { Same, Added, Removed }

enum class Lasting { Session, Agent, Always }

data class Question(
    val text: String,
    val header: String?,
    val options: List<Option>,
    /** More than one option may be picked. */
    val several: Boolean,
    /** The place of the option that the agent would take. */
    val recommended: Int?,
)

data class Option(val label: String, val description: String?)

/** What the person decided. */
sealed interface Decision {
    data object Allow : Decision

    data object AllowLasting : Decision

    data class Deny(val reason: String? = null) : Decision

    /** One for each question; null for one that was left out. */
    data class Answers(val answers: List<Given?>) : Decision

    /** The questions are closed without an answer. */
    data object Dismiss : Decision
}

/** The answer to one question: options by their labels, or the person's own words. */
data class Given(val picked: List<String>, val words: String?)

/** What has become of a decision that was made here. */
sealed interface Fate {
    /** It is on its way, or waits for the connection. It cannot be made again. */
    data class Going(val decision: Decision) : Fate

    /** The computer has it. */
    data class Taken(val decision: Decision) : Fate

    /** Somebody else was first, or the time had passed. */
    data object TooLate : Fate

    /** It did not arrive, and can be made again. */
    data object Failed : Fate
}
