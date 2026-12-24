---
status: proposed (2026-12-24); the scope and the defaults of decision 4 are the owner's, the rest is to be proven by the first slice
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
2. **The bytes have a connection of their own.** It goes to the same door, with the same pinned certificates (ADR 0010) and an application protocol name of its own, and carries raw bytes instead of JSON. The offers and the progress stay on the conversation's connection. A transfer yields to the conversation.
3. **The size is bounded by the free space of the receiving side alone.** Neither side holds more than a few blocks in memory. A transfer has no lifetime. It ends when it is complete, cancelled, or the phone is removed. The receiving side writes a partial file next to the target and a list of the blocks it holds, each with its digest. After a lost connection, a change of network or a restart it asks for the missing blocks only. A source that changed meanwhile is told, and never mixed. The file gets its name when every block is there and on the disk.
4. **On Wi-Fi the phone receives by itself, on mobile data it asks first** and says how large the file is. The person can change either: always ask, ask on mobile data (the default), never ask. A Wi-Fi that Android calls metered, such as another phone's hotspot, counts as mobile data. A transfer that began on Wi-Fi stops and asks when the phone falls back to mobile data.
5. **Files land where the person finds them.** On the phone that is `Download/Coy`, or a folder the person chose. On the computer it is the folder of the session the file was sent to, else `Coy` in the downloads. A file never replaces another, and nothing is opened or run by itself. A name is cleaned of what the receiving system cannot hold, and of paths.
6. **An agent sends with a tool**, under the rules its reading tools have: what it may not read it cannot send, and auto mode judges the call as any other. The conversation shows the file with its progress. A file the person sends from the phone goes to a session as a path on the computer, not as an attachment inside the prompt, so the limits of attachments do not apply to it.
7. **The work is done outside the window.** One crate does it, without a window or a session in it, and both the core and the phone's Rust use it. On the computer it runs in the core's process, so a transfer goes on when Coy's window is closed. The desktop and the app show offers and progress, which reach them a few times a second at most, and never touch the bytes.

On 7: a crate alone does not keep a window from freezing, since its code runs on the thread that calls it. The process and the thread do. The crate's border makes that hold: the desktop does not depend on it, and a rule of Clippy can forbid the desktop to read files itself.

## Order

1. The crate with its messages, tested against itself: a file of 20 GiB in constant memory (sparse, so that it costs no disk), breaks at every step, a changed source, a full disk.
2. The core's door and the software phone, both ways.
3. The app: receive, the question on mobile data, the setting, and "share to Coy" from other apps.
4. The agent's tool, and the row in the conversation on both sides.
5. The other direction for an agent on the phone, with issue #41.

## To be found out in the first slice

- What Android lets a long transfer do with the screen off. The app's service is of the kind for connected devices; newer versions have a kind of job of their own for transfers a person started, and limits for the others.
- Whether a second connection leaves the conversation as quick as it was on a poor mobile network, or needs a limit of its own.

## Considered

- **Raising Mixdog's limits.** Cheapest, but the three faults above stay. Those methods remain for what they serve today.
- **Binary frames on the conversation's connection** (ADR 0010 foresaw them). One lost packet then stops the conversation as well, because both share one stream.
- **A folder kept the same on both sides.** Another product, with conflicts and deletions of its own. Offers can carry it later.
