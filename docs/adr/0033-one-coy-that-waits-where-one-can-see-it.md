---
status: accepted (2026-12-25). The owner asked for both parts on that day; the way of asking at the first close is to be tried by them
---

# There is one Coy, and it waits in the tray only where the person can see it

The owner asked on 2026-12-25 for an explicit standby in the tray, whether or not upstream has one, and for a guard against Coy multiplying on the way. Upstream had a tray in its Electron app, which went with it (ADR 0015).

Until now every start of Coy was a program of its own with a window of its own, so ten presses on the icon were ten programs. The last window that closed ended the desktop, and the core stayed for a while or, with a phone connected, for as long as the computer was on, with nothing on the screen that said so.

The precedent is the owner's control centre for MacType. A gate lets one cold start at a time through, until the first program can be reached; every later start hands over to it and ends; and the end of a Windows session ends the program at once. That repository is under the GPL, so its design is taken and none of its code.

## Decisions

1. **One desktop for each core.** The first start takes a lock in the folder where the core says how it is reached, and keeps it until it ends. So a Coy that is tried out with a core of its own (`COY_RUNTIME_ROOT`) is another one, and one that nobody has installed is guarded as well. Another place for the data alone (`COY_HOME`) makes no second Coy, since the core is found the same way. The system takes the lock away in whatever way the program ends, so a crash leaves nothing behind that has to be cleared up.
2. **A later start hands over and ends.** It gives the running one what it was started with, and the right to come to the front. That includes the folder of a project that it was started in, as from a terminal: a new task opens there. The running one shows its window, or opens it when it has none. **No start becomes a second Coy because it has waited too long**: as long as somebody has the lock, it waits for them to be reachable, and when the lock comes free it takes it. A start that hangs ends by itself after three minutes (ADR 0028), which frees the lock. What counts there is no longer that a window is open but that the program can be reached, since one that begins in the tray has none. If the running one has a window and does not answer, the later start says so and lets the person end it. If somebody has the lock and nobody can reach them, it says how to end that program, whose number it does not know.
3. **A start that hands over says nothing about its version.** It is written down as neither a success nor a failure, or ten presses on the icon would send a good version back to the one before (ADR 0028).
4. **A Coy that waits is in use.** Whatever asked whether a window is open, to find out whether anybody uses a core or a version, asks whether a desktop runs.
5. **A second window is asked for by name** (New window, in the app and in the tray's menu), and belongs to the same program. A session is open in one of them at a time: whoever goes to it from another window gets the one that has it, so nobody writes to it in two fields. Windows that close together, because Coy quits or changes its version, come back together.
6. **Closing the last window does what the person has said it does.** At the first close Coy asks: wait in the tray, or quit. It remembers the answer, and Settings, General has it. Nothing is chosen beforehand.
7. **It waits only where it can be seen.** Where the desktop shows no tray, as GNOME without its extension, closing quits, and the setting says why. An icon that could not be put there counts as none. If the tray goes away from a Coy that waits, it shows its window after half a minute.
8. **The icon says what goes on.** Its tooltip and menu tell how many tasks run and whether one waits for the person, and it has a mark in that case. The menu opens Coy, a new task or a new window, and quits.
9. **Quit means that nothing of Coy is left.** The desktop, its core and the engines end. When a task runs, Coy asks whether to stop it, to quit once it is done, or not to quit. While it waits to quit, a small window says so, whether there is a tray or not. Whoever wants to reach the computer from a phone, or has an automation, needs the standby, and is told so where they set that up and the first time that they quit. Whoever ends the program from outside, as the end of the session on the computer does, is asked nothing: what was typed is kept.

   **"Restart" restarts** (the owner's words of 2026-12-26). The button says that and nothing else, and all windows close and open again at once, however many there are. Only when a task or a command in the background would stop with it does Coy ask: once the work is done, or now. Before, the button named what it would wait for, up to other windows, and a person who pressed "Restart when the other windows are closed" had not got what they wanted.
10. **A Coy that waits stays up to date.** Without a window and without work it starts the newest version that is ready, by itself, and waits on. Otherwise a Coy that is never closed would never change. Nobody sees whether that one starts, so the program before stays until it does. If it does not, the home goes back at once, and that version is not tried again by itself.
11. **Coy can begin its standby at the sign-in to the computer.** It is off until somebody switches it on, belongs to that person alone, and goes with Coy when it is removed.
12. **It costs next to nothing.** Without a window there is no graphics device, no connection to a display, no timer that draws and no question to a provider that nobody would see. It lets go of them ten seconds after the last window, since that may have been closed by mistake.

## What this takes away

Until now the core stayed for a phone after the last window had closed. After "Quit", and on a desktop without a tray, it does not: the phone reaches the computer and an automation begins only while Coy is open or waits in the tray. That is the other side of decision 9, and the pages where a phone is connected or an automation is written say it.

## Considered

- **Hiding the window** in place of closing it, as Electron apps do. It would be there faster, and keep the memory of the graphics card for days. The tabs, the drafts and the place of the window are kept already for the time after an update (`last_window.rs`), so a new window is as the old one was.
- **A named mutex of Windows.** The lock on a file does the same on both systems, and belongs to the home: two people at one computer, or a Coy that is tried out beside the installed one, are not in each other's way.
- **A tray icon from the first start on,** whatever the setting. An icon that does not say whether closing quits is what makes people distrust trays.
