---
status: accepted (2026-12-27). It follows from ADR 0042; the core's part is upstream's
---

# A person answers a command, at the computer or on the phone

With the work of 2026-12-26 from upstream an agent can run a command in a terminal of its own that asks something: whether to go on, a choice, a password, a code. The agent is told that the person answers on a card, and never reads the answer. A core that says this to an agent needs a place where the question is shown. Without one the command waits for 15 minutes, nobody knows of it, and it is ended.

## Decisions

1. **The question stands where a request for leave stands:** in the conversation, above the message field, and in the list of what waits. It shows the last lines that the command wrote, the question in the program's words, and the command with its folder.
2. **Buttons type what the question spells.** `[Y/n]` gets two buttons that send `Y` and `n`. A question with a third answer gets a field. Enter alone is an answer too.
3. **A password can be typed on the phone.** Upstream keeps this at the computer, because its phone comes in through a relay. Coy's phone is paired with a key that never leaves it, the connection is encrypted between the two alone (ADR 0023, ADR 0041), and the phone may already enter keys of providers and allow any command (ADR 0042: the phone is the person). Whoever is away from the computer is the one who needs it.
4. **What is typed goes to the command alone.** It is not in the transcript, in the agent's context, in a log or in an operation's record. The field hides a password and a code, and can be told to hide any other answer. It is emptied when it is sent and when the card goes.
5. **The first answer counts.** The question is shown on every device. Who comes later is told that it has been answered.
6. **An ordinary command that is found waiting cannot be answered.** Nothing could type for it. The card says so, and offers to end it, or to run it again where it can ask when the core offers that.
7. **What only may be a question does not look like one** (added on 2026-12-27, with the certainty that upstream gives a prompt). A command that was silent for long behind a line that can mean either stands above the message field as one line, with what the agent says that it does. "View" makes the card of it. It takes no keys away from who is writing, and the phone does not answer it from the list. When the terminal begins to hide what is typed, it is a question like any other.
8. **The card says what the command does** in the words that the agent gave with its call, beside the command itself. A request for leave goes on showing the command alone: there the person decides on what runs, and not on what is said of it.
