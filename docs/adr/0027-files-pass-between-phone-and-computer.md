---
status: accepted (2026-12-24); the scope and the defaults of decision 4 are the owner's. The first four slices stand: files pass both ways between the core and the app, an agent sends them with a tool, and the conversation has a card for them on the desktop and on the phone
---

# Files pass between the phone and the computer, whoever sends them

An agent on the computer makes a video, an APK or an archive, and the person wants it on the phone. The person has a recording on the phone, and the agent on the computer is to work on it. The owner asked on 2026-12-24 for both ways, for agents and people alike, with no limit of size that anybody notices, and for the same in reverse once an agent runs on the phone itself (issue #41).

## What there is

- The core lets a paired phone download a file that a conversation names (`transfer/authorizeRead`, `redeemGrant`, `readRange`, from Mixdog): 256 MiB at most, within thirty minutes, as base64 inside JSON on the connection the conversation runs on.
- Uploads (`transfer/beginWrite`) take 512 MiB, are thrown away after two minutes without a piece, and are closed to phones.
- The phone's app uses none of this. It has no button for a file, and no tool of an agent sends one to the phone.

Raising the numbers is not enough. A piece in base64 is a third larger, a long transfer holds up the conversation on the same connection, and one that breaks starts again from nothing.

## Decisions

1. **A file is offered, and the receiving side decides.** An offer has an id, a name, a size, who sends it (the person, or which session's agent) and what it is for. The other side accepts, and pulls the bytes. Both sides can offer and both can receive: nothing in the messages says "phone" or "computer", so an agent on the phone needs no second protocol.
2. **The bytes have a connection of their own**, one for each transfer. It goes to the same door, with the same pinned certificates (ADR 0010) and an application protocol name of its own, and carries raw bytes instead of JSON. A phone has four at most, and one of them is for files up to 8 MiB, so a photo does not wait for three films. A fifth takes the place of the one that has been silent for longest: after a change of its network a phone cannot say that the old ones are dead. The offers and the progress stay on the conversation's connection. A transfer yields to the conversation.
3. **The size is bounded by the free space of the receiving side alone, and a disk is never filled.** The smaller of 1 GiB and 5 % of the volume stays free. An offer to the computer, and each start on either side, also counts what the other open transfers to that volume still need. While it writes, the receiving side looks again every second and stops with `noSpace` before the reserve is touched; the transfer goes on once there is room. The receiver grants how far the sender may go, from what it has written and a window. The window is what arrives in 500 ms, and in 150 ms while the phone's conversation is in use (a frame of it in the last 3 s), never under 128 KiB, which transfers side by side share, or over 8 MiB. So neither side holds more than the window, a transfer yields to the conversation, and to pause is to grant nothing more. The connection of a paused transfer ends after 10 s, so that the phone's radio can rest, and to resume is to dial again. A transfer has no lifetime. It ends when it is complete, cancelled, or the phone is removed. The receiving side writes a partial file next to the target and a small record beside it. Bytes come in order, so what is missing is always the end of the file, and one number says where to go on. It is raised only when the bytes below it are on the disk. After a lost connection, a change of network or a restart the transfer goes on there, if the source has the same size and stamp and the last piece held (up to 1 MiB) has the same digest on both sides. A source that changed is told and starts again from nothing; bytes of two versions are never mixed. The sender holds itself to the version that was offered as well, when a connection comes and once a second while bytes leave: the person offered that one, and the other side may be anybody's by then. The file gets its name when every byte is there and on the disk.
4. **On Wi-Fi the phone receives by itself, on mobile data it asks first** and says how large the file is. The person can change either: always ask, ask on mobile data (the default), never ask. A Wi-Fi that Android calls metered, such as another phone's hotspot, counts as mobile data. A transfer that began on Wi-Fi stops and asks when the phone falls back to mobile data.
5. **Files land where the person finds them.** On the phone that is `Download/Coy`, or a folder the person chose. On the computer it is the folder of the session the file was sent to, else `Coy` in the downloads. A file never replaces another, and nothing is opened or run by itself. A name is cleaned of what the receiving system cannot hold, of paths, and of characters that do not show or that turn the direction of the text; a note is cleaned the same way. On Windows a file from a phone bears the mark of the web (`Zone.Identifier`, zone 3) before it gets its name, so that Windows asks before it opens one. Where a volume cannot hold the mark, the file lands without it.
6. **An agent sends with a tool**, under the rules its reading tools have: what it may not read it cannot send, and auto mode judges the call as any other. The conversation shows the file with its progress. The section "The agent's tool" says how. A file the person sends from the phone goes to a session as a path on the computer, not as an attachment inside the prompt, so the limits of attachments do not apply to it.
7. **The work is done outside the window.** One crate does it, without a window or a session in it, and both the core and the phone's Rust use it. On the computer it runs in the core's process, so a transfer goes on when Coy's window is closed. The desktop and the app show offers and progress, which reach them a few times a second at most, and never touch the bytes.

On 7: a crate alone does not keep a window from freezing, since its code runs on the thread that calls it. The process and the thread do. The crate's border makes that hold: the desktop does not depend on it, and a rule of Clippy can forbid the desktop to read files itself.

## Order

1. _Done._ The crate with its messages (`mixdog-parcel`), and a file that is sent and a folder that receives for the computer (`mixdog-parcel-folder`). Cut after every byte count in both directions, with and without a crash of the receiver, a transfer ends with the file that was sent. 20 GiB went through in under 9 MB of memory. The phone gets a store of its own, held to the same kit of checks.
2. _Done._ The core's door (`coy-files/1`, at most four connections for each phone), the book of transfers (`mixdog-parcel-book`; what ended stays 30 days, and the newest 200 of each phone, so that no phone can make the core forget another's), the methods `files/…`, and the phone's core with the software phone, both ways. A transfer goes on after a restart of the core and of the phone's program.
3. _Done, but for what only a phone shows._ The app: receive, the question on mobile data, the setting, and "share to Coy" from other apps.
4. _Done, but for what only a phone shows._ The agent's tool, and the card in the conversation on the desktop and on the phone.
5. The other direction for an agent on the phone, with issue #41.

## The agent's tool

`send_to_phone` takes one to twenty files, a line for the person and, when several phones are paired, the name of one. It offers the files and answers at once, for a phone may be off for a day.

1. **It is there whether a phone is paired or not.** A list of tools that moved with the phones would throw the prompt cache away (ADR 0026). So the tool stands in the list of those that are loaded when they are needed, where it costs a session one line, and that line names no phone. Which phones there are, only an answer of the tool says.
2. **Each file is judged as a `read` of it.** The path is put to the session's policy under the name `read`, so every hook and every question that keeps a reading tool from a file keeps this one from it, also a hook that has never heard of phones. A hook that would have something else read instead refuses the file. The files that may go do so, and the answer says of each what became of it.
3. **A file that can hold a secret is asked about every time.** The list that says which these are is the one that already keeps such files from paired devices and out of hand-offs between sessions. No mode, no earlier answer and no judge replaces the person here, and where nobody can be asked the file stays. Reading such a file is allowed without a question in most modes, but here the file itself goes to another device.
4. **The judges of auto mode read more than the arguments.** A path does not say how large a file is, that it can hold a secret, or that it leaves the computer. A tool can now say what a call would do, and this one does. The words are Coy's, not the model's.
5. **Several phones and none named: nothing goes.** They can belong to two people. The answer names them.
6. **A sub-agent's file comes from the session at the top.** That is the one the person knows, and the one the phone can open.
7. **The result names each transfer in `toolMeta`** (`send-to-phone`), or a word for why there is none, so that a screen can follow the files and say it in the person's language.

## The card in the conversation

The call is over at once, and its card follows the files for as long as they take. The model of it lies in `coy-presentation`, which the phone's Rust uses too.

1. **One question for all cards.** The desktop asks `files/list` and `reach/read` once for each connection, and then goes by `files/changed` and `reach/updated`. News of a file that no open conversation shows draws nothing.
2. **The card says when the core has forgotten a file.** Its name, its size and the phone's name are in the call itself. How it fared is not, and the card does not guess.
3. **A file that waits says what for**: access that is off, a phone that is not connected, other files before it, or the person. The core does not hear whether a phone asks because of mobile data or because it always asks. So the card says what is true of both: on mobile data the phone asks first, and the answer is given there. A phone that is there gets three seconds before the card says so, for on Wi-Fi it answers by itself.
4. **What did not go says why and what helps**, in the words that the phone's app has for the same case. "Try again" is offered only where the core would go on.
5. **On the phone that is meant, the card is a way to the file.** What it says comes from the phone's own list of files, which knows more than the core: that the person is asked, that a file waits for Wi-Fi, where it landed. So the card asks, pauses, opens and shares as the page of the files does.
6. **Of another phone's files a phone hears nothing.** The core lists for each phone its own transfers and takes no word about any other, and it tells no phone which others there are. So the card there names the files and what was not sent, says where to look for the rest, and has no buttons.

## On Android

Found out on 2026-12-24, in Android's documentation and its sources (`main`), and decided by it. What a phone has yet to show is said.

1. **The service that keeps the app connected carries the files too.** Its kind, `connectedDevice`, has no limit in time, where `dataSync` gets six hours a day from Android 15 on. A service in the foreground may use the network and hold a wake lock while the phone sleeps (`PowerManagerService` ignores the wake locks of apps that are less than that). The app holds one only while bytes move, for a minute at a time. A lock on the Wi-Fi helps up to Android 13; from 14 on it holds only while the screen is on, so the app takes none there.
2. **A job a person started (Android 14) is only the alarm for Wi-Fi.** It has to be planned while the person sees the app, and a file that an agent sends comes when nobody does. For "receive on Wi-Fi" it fits: nothing has to be held until then, and the phone starts the app when there is Wi-Fi. Below Android 14, or where the phone does not take it as one, an ordinary job does it in pieces of ten minutes.
3. **A file is written where it will lie, from its first byte.** In `Download/Coy` it is an entry of the phone's `MediaStore` that is pending: hidden from other apps, and there after a restart of the phone and an update of the app. So a file of 3 GB needs its room once. The phone throws a pending entry away seven days after it was last called one. The app calls it one again with each connection and at each start. A transfer that rests longer than that without the app being opened begins anew. In a folder that the person chose it is a hidden document that is renamed at the end.
4. **What is shared is lent.** The right to read it ends with the share sheet, unless a service takes it over, and then with the service. So the sheet hands it to the service, which stays for as long as such a file waits, also when the computer is off. The phone gives it back to a service that it had to end, but not after a restart. A share of up to 256 MB that takes no more than a tenth of the free space is therefore copied into the app's folder first, and survives that too. What the person picks in the app itself is read where it lies for as long as they like. A file that cannot be read any more says so, and that it has to be shared again.
5. **A file sent over mobile data may go over it.** The sheet says that it will. Where it says nothing, on Wi-Fi or without any network, the rule of decision 4 holds: the file stops and asks when the phone comes to mobile data. The same goes for a file that the person resumes, and an answer counts only when the question spoke of mobile data. Mobile data that costs nothing by the byte is mobile data.
6. **A message names a file by its way from the session's folder** (`./voice.m4a`), and goes when the file is there. A phone hears no path of the computer, but what the file is called where it landed: a name that was taken gets a number.
7. **The app may ask Android to install an app** (`REQUEST_INSTALL_PACKAGES`). Without that Android shows no installer. It opens on a tap alone, and asks the person itself.

## To be found out

- On a phone: the speed and the battery with the screen off, what a Samsung does to the service, and whether the right to read a share comes back after the phone ended the app.
- Whether a second connection leaves the conversation as quick as it was on a poor mobile network. On an emulated line it needs the limit of decision 3. The median answer to a small request beside a transfer, on a line of 20 Mbit/s with a round trip of 50 ms: 52 ms without a transfer, about 550 ms with a fixed window of 8 MiB, 140 ms with the rule, which keeps 18 to 19 Mbit/s for the file. At 5 Mbit/s and 100 ms: 105, about 1800 and 190 ms. Beside four transfers it is the same, about 190 ms at 5 Mbit/s; with 128 KiB for each it was 640. The first request after a pause takes 400 to 460 ms, since the window is still the large one. A real mobile network has not been measured.

## Considered

- **Raising Mixdog's limits.** Cheapest, but the three faults above stay. Those methods remain for what they serve today.
- **Binary frames on the conversation's connection** (ADR 0010 foresaw them). One lost packet then stops the conversation as well, because both share one stream.
- **A folder kept the same on both sides.** Another product, with conflicts and deletions of its own. Offers can carry it later.
- **A list of blocks with their digests**, as this ADR first had it. It allows holes, but nothing here makes any: one connection delivers in order. The list would have cost a digest of every block on both sides and a record that grows with the file.

## Known limits

- What an archive holds is not looked at, and a secret under a harmless name is not known as one. The question of the agent's tool guards against a slip. An agent that may use the shell can copy a file under another name first.
- The reserve is kept for each volume as the system numbers it. Two volumes that share their free space (subvolumes of btrfs, volumes in one container of APFS) count as two when promises are added up. The look while writing still keeps the reserve.
- A family of emoji in a name falls apart into its members, because the character that joins them has no width of its own.
- Other bytes under the same size and time of change, deeper than the last 1 MiB of what is held, cannot be noticed.
- A stick with FAT or exFAT may give a file another number when it is plugged in again. That reads as a change, and the transfer starts over.
- A share is lost when the app is ended in the moments before it is noted. Three thousand files take some of them.
- The number is raised before the sender knows, so a crash between the file's naming and the note of it can bring a second copy, never a loss.
