---
status: accepted (2026-12-25). How automations and goals are laid on what the core can do is to be tried by the owner
---

# An automation has an agent of its own

The core runs schedules (`mixdog-services`, `scheduler`). A run is no session: it is a turn in the home thread of the bot that owns the schedule, and Mixdog has one representative bot that owns them all. Coy's desktop shows no bots. A person who opens an automation wants its runs, its folder, its model and what it may do, each apart from those of the next one.

## Decisions

1. **Each automation gets a bot that nobody sees**, `automation-<id>`, made when it is saved and deleted with it. Its home thread holds all of its runs and nothing else, and stands among the sessions with the mark of an automation. The bot carries the model and the rights.
2. **What a run may do is decided when it is written.** In a run nothing asks: what waits for an approval elsewhere is done at once. The form says so, and has two switches. "Change files" is on. "Send and publish" is off and blocks the ten kinds of action that reach other people, for nobody sees them go. Payments and deleting for good outside this computer are always refused by the core, and the person's forbidden commands and auto mode hold as everywhere (ADR 0031, ADR 0021).
3. **A question stops an automation.** A run in which the agent asks something waits without end, and what is due meanwhile is skipped. The agent is told not to ask, the form warns, and the line of such an automation says it and leads to the answer.
4. **It runs only while Coy is open or waits in the tray** (ADR 0033), and every place where one is written says so. The core ends itself seconds after the last desktop has left it, whatever is scheduled. No window is needed.
5. **A missed run is told on evidence.** The core does not note one, so the desktop remembers the next time that it saw, and says that nothing ran then only when that time has passed without a trace. It says nothing of times that it never saw.
6. **The words and the next times come from the core's own reader of a cron line**, whose source the desktop builds in. A second reader would differ from it on some line one day.
7. **A goal belongs to the message field**: set from the plus sign or with `/goal`, shown over the field while there is one, and told in the conversation when it is reached or given up. A new one may take an hour unless the person says otherwise. When the agent ends a turn without doing anything, the core calls the goal active and starts no further turn. The line then says that it stands still, and its button writes the message that sends the agent on.

## What the core should do instead

- Keep running, or be started by the system, while a schedule is armed.
- Note a run that was missed and why one failed, and tell its clients when a schedule changes.
- End a question in a run after a while, or refuse it.
- Make a home thread anew after it was deleted. Until then a session with runs offers neither to delete nor to archive it.
- Go on with a goal, or call it stalled.

## Not built

Webhooks. The relay that gave them a public address is gone from Coy (ADR 0003), so nothing outside this computer could call one.
