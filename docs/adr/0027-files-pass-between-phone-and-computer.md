---
status: accepted (2026-12-24); the scope and the defaults of decision 4 are the owner's. The first two slices stand: files pass both ways between the core and a software phone; the app is to come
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
6. **An agent sends with a tool**, under the rules its reading tools have: what it may not read it cannot send, and auto mode judges the call as any other. The conversation shows the file with its progress. A file the person sends from the phone goes to a session as a path on the computer, not as an attachment inside the prompt, so the limits of attachments do not apply to it.
7. **The work is done outside the window.** One crate does it, without a window or a session in it, and both the core and the phone's Rust use it. On the computer it runs in the core's process, so a transfer goes on when Coy's window is closed. The desktop and the app show offers and progress, which reach them a few times a second at most, and never touch the bytes.

On 7: a crate alone does not keep a window from freezing, since its code runs on the thread that calls it. The process and the thread do. The crate's border makes that hold: the desktop does not depend on it, and a rule of Clippy can forbid the desktop to read files itself.

## Order

1. _Done._ The crate with its messages (`mixdog-parcel`), and a file that is sent and a folder that receives for the computer (`mixdog-parcel-folder`). Cut after every byte count in both directions, with and without a crash of the receiver, a transfer ends with the file that was sent. 20 GiB went through in under 9 MB of memory. The phone gets a store of its own, held to the same kit of checks.
2. _Done._ The core's door (`coy-files/1`, at most four connections for each phone), the book of transfers (`mixdog-parcel-book`; what ended stays 30 days, and the newest 200 of each phone, so that no phone can make the core forget another's), the methods `files/…`, and the phone's core with the software phone, both ways. A transfer goes on after a restart of the core and of the phone's program.
3. The app: receive, the question on mobile data, the setting, and "share to Coy" from other apps.
4. The agent's tool, and the row in the conversation on both sides.
5. The other direction for an agent on the phone, with issue #41.

## To be found out

- What Android lets a long transfer do with the screen off. The app's service is of the kind for connected devices; newer versions have a kind of job of their own for transfers a person started, and limits for the others.
- Whether a second connection leaves the conversation as quick as it was on a poor mobile network. On an emulated line it needs the limit of decision 3. The median answer to a small request beside a transfer, on a line of 20 Mbit/s with a round trip of 50 ms: 52 ms without a transfer, about 550 ms with a fixed window of 8 MiB, 140 ms with the rule, which keeps 18 to 19 Mbit/s for the file. At 5 Mbit/s and 100 ms: 105, about 1800 and 190 ms. Beside four transfers it is the same, about 190 ms at 5 Mbit/s; with 128 KiB for each it was 640. The first request after a pause takes 400 to 460 ms, since the window is still the large one. A real mobile network has not been measured.

## Considered

- **Raising Mixdog's limits.** Cheapest, but the three faults above stay. Those methods remain for what they serve today.
- **Binary frames on the conversation's connection** (ADR 0010 foresaw them). One lost packet then stops the conversation as well, because both share one stream.
- **A folder kept the same on both sides.** Another product, with conflicts and deletions of its own. Offers can carry it later.
- **A list of blocks with their digests**, as this ADR first had it. It allows holes, but nothing here makes any: one connection delivers in order. The list would have cost a digest of every block on both sides and a record that grows with the file.

## Known limits

- The reserve is kept for each volume as the system numbers it. Two volumes that share their free space (subvolumes of btrfs, volumes in one container of APFS) count as two when promises are added up. The look while writing still keeps the reserve.
- A family of emoji in a name falls apart into its members, because the character that joins them has no width of its own.
- Other bytes under the same size and time of change, deeper than the last 1 MiB of what is held, cannot be noticed.
- A stick with FAT or exFAT may give a file another number when it is plugged in again. That reads as a change, and the transfer starts over.
- The number is raised before the sender knows, so a crash between the file's naming and the note of it can bring a second copy, never a loss.
