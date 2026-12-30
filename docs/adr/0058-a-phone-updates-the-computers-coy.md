---
status: accepted (2026-12-30)
---

# A phone updates the computer's Coy

The owner wants to see a new version from the phone while away, have Coy on the computer fetch it and start again, and come back to it on the
same phone.

## Decisions

1. **A press on the paired phone counts as a press at the computer.** This extends ADR 0028, decision 4. The phone may ask for a look now,
   take today's second version without waiting for tomorrow, or stop a download. The desktop chooses the release, checks its proof and puts it
   beside the one that runs, just as it does for a person at the computer.
2. **The desktop says what it knows.** It gives the core its report at each connection and when something changes. The core passes it on in
   the section `Update` and takes it away when the desktop goes. What the report means, and what can be asked for next, is written down once
   in `coy-presentation`. The phone does not count the tasks it sees: the desktop counts what a restart would stop.
3. **One press to download and start again.** If the version is there already, only the restart is left. While work is in the way the person
   can take the press back or say to stop the work and restart now. A program in a terminal is work too. Neither press cuts off somebody
   typing or gives up what is written and not saved: the restart comes once that is done. A question that stands open on the computer, such
   as the one before Coy quits, holds nothing back: whoever asks from afar may have left it there. Where all accounts share Coy, somebody
   at the computer still has to allow the installation.
4. **The desktop answers before it goes.** Its last report says that it restarts, so that the phone shows no broken connection.
   A Coy that waited in the tray waits there again. One with windows brings them back. The new desktop
   takes over from the older core as at any other start. The phone connects again with the key it has.

## Considered

- **A program on the phone sends the file.** It would fetch a computer's archive on a mobile connection and send it a second time. The computer
  would still have to check it.
- **The core updates itself.** It knows neither what the windows would lose nor which program to start in the tray. The desktop knows both.
- **A question at the computer.** Whoever pressed the button is away. Where the answer matters, the phone says what is in the way instead.

## Consequences

An answer says the press was taken, not that the new version works. The running version after the phone comes back tells that. There may be no
report for a while, just as there is none with an older desktop or a core on its own.
