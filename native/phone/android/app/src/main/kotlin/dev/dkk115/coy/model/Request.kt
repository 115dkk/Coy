package dev.dkk115.coy.model

data class RequestRef(val computer: String, val id: String)

/** Something that waits for the person: leave for a call, questions of an agent, or a command that asks. */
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

    /**
     * A running command asks something ([question], in the program's own words), and the answer is typed for it. [before]: the last lines that
     * it wrote. [yes] and [no] are what it wants typed for the two. Without [takesAnswer] nothing can be typed for it as it runs now.
     * [said]: what the agent says that it does. It may only work on in silence while it is not [sure].
     */
    data class Command(
        val command: String,
        val said: String?,
        val sure: Boolean,
        val question: String,
        val before: List<String>,
        val kind: Prompt,
        val yes: String?,
        val no: String?,
        val takesAnswer: Boolean,
        val canRunAgain: Boolean,
    ) : Asks {
        /** Whether the answer is written. A question for a yes or a no that does not spell the two has nothing to put on buttons. */
        val written: Boolean
            get() = takesAnswer && (kind == Prompt.Text || kind.secret || (kind == Prompt.YesNo && (yes == null || no == null)))
    }

    /** It can be allowed at the computer alone, and refused from here. */
    data class AtTheComputer(val what: Handing, val word: String = "") : Asks
}

/** What a command wants typed. [Key]: any key, or Enter. */
enum class Prompt(val secret: Boolean = false) { YesNo, Text, Password(true), Code(true), Key }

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

    /** The command runs now, and by these rules from now on without a question. */
    data class AllowBy(val rules: List<String>) : Decision

    data class Deny(val reason: String? = null) : Decision

    /** One for each question; null for one that was left out. */
    data class Answers(val answers: List<Given?>) : Decision

    /** The questions are closed without an answer. A command goes on waiting, and asks no more this way. */
    data object Dismiss : Decision

    /** A line for a command; an empty one is Enter alone. [secret]: nobody is to see it, and nothing here prints it. */
    data class Typed(val text: String, val secret: Boolean = false) : Decision {
        override fun toString() = "Typed(secret=$secret)"
    }

    /** The command that asks is ended. */
    data object Stop : Decision

    /** The same, and it runs once more where it can ask. */
    data object RunAgain : Decision

    /** What is kept of it to say what became of it: not what was typed. */
    fun kept(): Decision = if (this is Typed) Typed("", secret) else this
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
