---
status: proposed (2026-12-24). It comes before the page tab shows the web (ADR 0002, ADR 0009)
---

# The engine can do no more than show pages

The page tab shows pages of this computer only, for two reasons that ADR 0009 names: Servo has no sandbox of its own that works on Windows, and the engine holds the token that every local client holds. A page that takes the engine over can today read the person's files, start programs, and tell the core to do what the person's desktop may. Rendering is good enough for much of the web (ADR 0002), so this is what stands between Coy and a browser.

## What the engine needs, and nothing else

- The network, this computer included: a page of the person's own is on `localhost`.
- Fonts, the system's libraries, and what a software or hardware renderer opens.
- Its profile's folder, to write.
- The frame channels and the Page links of its pages, and its connection to the core.
- The files that the person picks for a page, to read.

It starts no program, reads no other file of the person's, and speaks to no other program of theirs.

## Decisions

1. **A token that is good for the engine's claim alone.** The core makes one for each start of the engine and forgets it with that engine. One connection can present it, and that connection is marked as the engine's from its first byte on. One list, looked at before any method is called, says what such a connection may do: `initialize`, `host/claim` for the host id that the token was made for and with the one method it serves, `host/browser/pages`, and the answer to what the core has asked this very connection. A method that is added later is closed to it. It hears nothing that is told to every client, and it cannot answer what was asked of somebody else, such as whether a command may run. The list stands at the door and not in the table of methods: `Origin` belongs to upstream, and a new kind of it would touch every place that tells them apart.
2. **The engine shows no page before it is fenced in.** Fenced means that it has tried each forbidden thing and failed at it. If it cannot be fenced, it says so before it claims, and Coy goes on with pages of this computer only, as now.
3. **Linux: the process gives up its rights itself**, with Landlock and a seccomp filter, before it starts its first thread: Landlock binds the thread that asks and those that come of it, and Servo has some fifty. So what Servo opens while it starts is on the list as well. Landlock leaves reading for the system's folders, fonts and the renderer's devices, and writing for the profile, the renderer's cache and the folder of the frame channels. The filter refuses, with an error and not with an end, to start programs, to trace, and to make sockets other than those of the internet and those that name lookup needs. A socket to the session's bus would start programs for whoever asks, and Landlock covers such sockets only from its ninth version on. It needs a kernel with Landlock (5.13 and later, where it is switched on).
4. **Windows: the engine starts itself a second time, fenced.** Windows gives a process its token when it is made, and no process can restrict its own afterwards. So the program that the core starts only prepares the second one, passes the core's line to it, and ends with it. The second has a restricted token at low integrity and is in a job. The person's own name in that token counts only where something is denied, so files that belong to the person are closed to it and those that everyone may read are open; it can write only where a folder's label says so. The job lets it start no program, read no clipboard, reach no other program's windows, and end no session. Firefox's process that draws has a token and a job of this kind. Not an AppContainer, though that is stricter: Windows cuts it off from `localhost`, and only an administrator can change that.
5. **It gets no way to the person's screen.** The core stops passing on the names of the display, of its key and of the session's bus. The engine does not need them: a running one has no connection to either (looked at on Linux, 2026-12-24).
6. **A picked file is brought to the engine.** The desktop puts the file into a folder of that page which the engine may read, as a clone where the file system can do that and as a copy where not, and the folder goes with the page. The engine is told no path of the person's.
7. **One process still holds all pages.** A page that takes the engine over sees the other pages of that engine, their cookies included. Servo can give each page a process of its own, but its sandbox for them does not exist on Windows. That is the step after this one. Until then the web gets a second engine process with a profile of its own, apart from the pages of this computer.

## What it does not do

An engine that was taken over can still reach every service on this computer and in the home network that asks for no password, as the network process of any browser can. A page that was not may not: that is Servo's to keep, and is part of the trial before the web is opened.

## To be found out in the first slice

- Whether the network, name lookup and TLS work under decision 4's token. Firefox's process that draws has no need of them, so it proves nothing here.
- Which files, devices and calls Servo needs after its start on both systems. On Linux a running engine maps the graphics driver, fontconfig's caches, fonts, its profile and the frame file that it makes itself.
- Fonts that a person installed for themselves alone. On Windows they lie in the person's own folder, and Firefox opens them for its process by a rule of its own. Many people in Korea have their fonts there.
- Whether the desktop can open the frame channel that a process of low integrity has made, and whether the engine's file can be started from a folder that belongs to the person alone.
- That a build without the fence is noticed: the self test in CI tries each forbidden thing and fails when one succeeds.
