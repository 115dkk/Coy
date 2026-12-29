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

## Found in the first slice (2026-12-24)

Seen on Linux with a real engine behind the fence, and on Windows with the fence alone; Servo behind it there is being tried.

- **Name lookup needs no socket but those of the internet.** Refused every other kind, the C library asks the name server itself, whether the system has `systemd-resolved`, `nscd` or neither. So no socket with a name is allowed at all. Names that end in `.local` are lost with that.
- **No graphics card.** The engine draws in software and opens none, and the card's driver is the largest part of the kernel that a page could attack. Whoever lets it draw with the card adds the device.
- **The caches are the engine's own.** Other programs run what lies in the person's cache of Mesa, and read the one of fontconfig without a second look. An engine that could write there would be out.
- **The filter covers more than decision 3 says.** Landlock leaves open who may read a file, its times, being told of its changes, memory and messages that programs share by a number, and asking the kernel through `io_uring`, which no filter sees.
- **On Windows everything holds behind the token that was feared for:** name lookup, the web, `localhost` and the fonts of the system (`windows-2022`). What did not hold was Servo's talk with itself. Its threads use named pipes, and Windows opens a pipe without rights of its own to the person who made it, a name that counts for nothing behind the fence. All of Servo is in one process, so its channels now stay in memory (`ipc-channel`, `force-inprocess`). A Servo with a process for each page would need pipes with rights.
- **On Windows the engine gets a window station of its own.** Windows does not put a job with rules for windows into another job, and the core keeps the engine in one. The clipboard and all windows belong to a station, so with its own the engine has neither, whatever the job says.
- **The engine's folders are opened to the person's session at the computer**, the one name that counts in the engine's token and is the person's alone. The processes that other browsers fence in have it too and are denied by the mark `RESTRICTED`, which their tokens have and this one has not.
- **The program and the person's own fonts are opened in the same way**, for reading and to that session alone: they may lie in the person's folder, which the token shuts out. The entry of the session before is taken out when the next one is put in. No other person at the computer gains anything by it, and no other entry is touched. Another browser's fenced process could read those files, since a folder of the person's is no place for Coy to deny somebody.
- **An engine that was taken over can make its folder lead elsewhere on Windows.** So nothing is deleted or given rights there through a link, and it is deleted only from behind the fence.

- **Room at the core's door.** 130 sockets that said nothing kept a person's next window out, and more than the core may have files ended its listener until the core was started again. Any program here can open them, the engine behind its fence as well. Now a socket takes nobody's place before it has shown a token, the one that has waited longest goes when too many wait, and the listener goes on after an error. With 1,100 silent sockets a client comes in at once.

To be solved before the web is opened:

- **Names after a change of the network.** Where `/etc/resolv.conf` is a file and no link, as on Debian, whoever keeps it puts a new file into its place. The fence knows only the old one, and the engine finds no names until it is started again.
- **A frame file that is made shorter.** On Linux 5.13 to 6.1 nothing keeps the engine from it, and the system ends the desktop when it reads a part that is gone.
- **An engine that says it has a page stays.** The core ends one that has had none for twenty seconds, by the engine's own word. One that was taken over goes on after its last tab is closed, until the core ends.
- **A name for each kind of engine.** A second engine, for the web, would belong to the same session as the first and could open its folders. On Windows each kind needs a name of its own in its token, which the other's folders deny. Solved on 2026-12-25 (ADR 0030, decision 9): the process of an engine, its threads and its desktop deny the other's name as well, for the session's name would have opened its memory too. At each start an engine tries to get into the folders of the other one.

## Found in the second slice, the token (2026-12-24)

- **The engine's messages go no way that others go.** All of them end in one file (`mixdog-app-server/src/server/engine.rs`), which answers the four it knows and refuses the rest. So neither the lanes, where a full one puts out another client's call, nor what a call does before it is looked up is open to it.
- **What a client declares gives it more than any method.** With `initialize` alone, a client gets every approval to answer, runs the person's calls to models, or sends pictures. So what the engine says there, and in its claim, is compared word for word with what `coy-engine` sends. Whoever changes the one changes the other; a wrong word is refused, and the engine does not start.
- **It is told by a list as well.** The core tells every connection of this computer, unasked, of the person's phones, of their pairing and of the files that pass between them. An engine's connection takes nothing but answers and the question for a page, whoever sends it.
- **To the core it is no client.** It is not reported as one. Until its claim it used to keep the core running, and it stood among the connected clients.
- **The token is spent by the first who shows it**, let in or not, and goes with the engine, however that ends. Whoever came in with it is out then too, should something that the engine left behind still hold the connection.
- **The token is worth something only behind the fence.** The one of all clients lies in a file (`daemon.json`) that every program of the person's can read. On Linux the fence keeps the engine from it, which was tried once by hand. On Windows the file's rights should, and nobody has tried. The self test tries another file, not this one.

## Amended: pages of agents (2026-12-28)

The engine answers more than it did, and can still ask for nothing. Its list in decision 1 grows by the notifications about a page that the core opened for an agent: where the page is, that the person has touched it, that a script of it asks something ([ADR 0055](0055-agents-browse-in-tabs-of-their-own.md)). One about any other page is dropped. The agents' pages of the web are in a process and a profile of their own, so a page that takes that engine over sees none of the person's.

There is a second kind of such a connection since [ADR 0056](0056-a-person-shares-a-tab-of-their-own-browser.md): the add-on in the person's own browser, which joins through `coy`. The core tells the two apart by the token that it has made, and never by what a connection says of itself. The add-on's list is a different one. It shows no pages, counts none, and can offer a tab, which an engine cannot.
