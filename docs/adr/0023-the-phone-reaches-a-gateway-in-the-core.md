---
status: accepted (2026-12-23); refines ADR 0003 and ADR 0010 for the first milestone
---

# The phone reaches a gateway in the core, and is let in by a contract number

[ADR 0003](0003-direct-remote-connections-without-a-developer-relay.md) and [ADR 0010](0010-reach-relies-on-device-pinned-tls.md) chose direct connections with pinned TLS and protocol 2 inside. They left three problems. The core admits only clients of its own version. The UAC Remote Controller's listener is a rendezvous relay, not a TLS endpoint, and what we called a certificate is a raw public key. Finally, the core used to stop after the last client left. A phone needs to reach it precisely when nobody is at the PC.

The first milestone is a phone on the same network as the PC: pair, list sessions, continue a conversation, start a task and answer an approval.

## Decisions

1. **The Remote gateway lives in the core** (`mixdog-reach`). It listens on TCP port 22690 unless changed, only while access is on or a pairing is under way. TLS ends in `coyd`. A paired connection reaches the hub as a Relay-origin connection. This is the name of a set of permissions, not a server on the way to the PC.

   A socket has ten seconds for TLS and the WebSocket upgrade. Until it proves a known key it takes no place in the hub. The listener has 32 places, at most four per IPv4 address or IPv6 /64. Eight of the 32 are reserved for addresses where a paired phone proved a key during this run. At capacity a new arrival displaces a socket that got least far at the busiest eligible address, or at its own address if that is full. An origin is one IPv4 address or one IPv6 /64. Until a paired phone proves its key there, an origin can start five handshakes per second with a burst of ten. The gateway tracks up to 64 such origins. When the table is full, a new origin waits for a free entry. A busy sender can delay a phone. An address never grants access.
2. **Keys, not certificates.** Both sides present raw P-256 public keys (RFC 7250) under TLS 1.3 and pin the other side's key at pairing. There are no X.509 names or expiry dates. The PC's private key lives in the core's secret store, the Android key in Android Keystore. The association ID is the connection's principal for reconciling operations after a reconnect.
3. **A contract number, not the app version.** A phone that proved its key names its contract in `Coy-Phone-Contract` when upgrading `/phone`. Outside the range served, the gateway answers `426` with the oldest and newest numbers and the core version. On success the phone core uses the version from `Coy-Core-Version` for `initialize`. Local clients keep the existing version check. A compatible addition is one an older reader can skip. Incompatible changes to the methods and notifications the phone uses require a new contract number.
4. **Pairing** uses the same port and its own ALPN (`coy-pair/1` rather than `coy/1`). The QR code carries the PC's key digest, a single-use secret, the port and up to eight addresses. The phone commits to a random value, the PC answers with its own, then the phone reveals its value. Both show six digits. The person confirms on the PC. A code lasts two minutes and admits one attempt by one phone. A new code gets a new secret. If the advertised addresses change before a phone takes the code, the old code expires and the screen gets a new one for two minutes. The comparison does not change. If startup fails, clients that obtained the reserved pairing ID receive `ended`.

   The core starts the bundled `coy-desktop --pairing-screen`. Only the program's standard pipes carry the invitation and the answer. No RPC method gives out the invitation or accepts a match. The introduction comes before the code. Esc leads back, there is no countdown, and the program draws on each monitor at its own scale. Computer Use is refused while pairing on both systems.

   On Windows the program starts on a private desktop accessible to the user and SYSTEM. The core checks for an active, unlocked session and the input desktop `Default` before starting and again after the first frame is ready. When pairing ends, the core switches back if the private desktop has input. If `Default` has input, it does nothing. Otherwise a separate thread keeps both handles and checks every 250 ms until either case applies. It retries failed switches at the same interval. The thread ends with the process and does not delay shutdown. The program also knows the way back if the pipe ends. A kill-on-close job ties the program to the core. A core that is killed runs no destructors, but the job ends the program with it, and Windows shows the ordinary desktop again once nobody holds the private one. The Windows lab in CI kills the core under the screen to see that. On Linux the screen consists of full-screen windows on the ordinary desktop.

   This separates the screen from ordinary Windows desktop hooks and windows. It is not a boundary against a program running with the person's rights. Such a program can open the private desktop or write `phones.json` directly.
5. **Phone access belongs to the local client alone.** A phone can write the ordinary config registry, so the switch and port go in `<data>/reach/settings.json`, not a config section. The list of paired phones goes in `reach/phones.json`. Both files are private, versioned and replaced atomically. Unreadable settings mean off. An unreadable list admits nobody. The list records the digest of the PC key the phones know. A legacy list gets the digest on the next write with a key available. A missing or different key prevents listening until the key is restored or all phones are removed. An unreadable list does not authorize a new key.

   Turning access off and removing a phone take effect before the write. Coy reports a failed write and retries it. If a removal cannot be saved, Coy tries to move the old list aside. A restart then admits no phones. If both operations fail, a restart can undo the removal. The removal warning takes precedence over a settings problem.
6. **Reach starts on the LAN.** The first addresses come from the QR code. Before TLS the listener rejects sources outside loopback, RFC 1918, 100.64.0.0/10, link-local, IPv6 unique-local and the PC's own interface networks. It uses the IPv4 mask or the IPv6 prefix, with at least 64 bits for IPv6. DNS-SD and the other reach modes of ADR 0003 can follow. An address is a hint. The key decides.
7. **The phone core** is a Rust workspace of its own (`native/phone`) over `mixdog-app-server-client`, `coy-presentation` and `mixdog-reach-wire`, bound with UniFFI. A software phone can use a key in software for tests.
8. **The core stays up while access is on and a phone is paired.** A drain cancels pairing and blocks new pairings. Connected phones can follow running turns. Release stops the gateway before the final barriers. If its budget expires, the barriers still run. This does not start Coy at login.
9. **The old remote goes last.** The gateway stands beside `mixdog-remote` and uses its device registry. Gateway connections cannot call `remoteAccess/deliverScreenControllerKey`. When an association ends, the core revokes file grants, ends live views and removes the notification device asynchronously. Pairing the same key again ends the old association. Moving readers of the old roster and deciding what replaces the webhook tunnel come before the deletions in ADR 0010.
10. **Attachments go through `blob/put`** as the desktop's do. The binary lane of ADR 0010 can wait for live views of the PC's screen.

## Considered

- **Equal versions, with the PC handing over its APK.** Pre-releases can arrive several times a day. Android asks the person to confirm each install.
- **Letting any version in.** A phone could fail in the middle of a conversation instead of at the door.
- **Terminating TLS in a separate process.** A second program to keep alive, let through the firewall and update, for a parser that rustls already keeps apart from the core's state.
- **UAC's framed transport.** Its pairs live an hour at most and its frames hold one approval.

## Consequences

- Windows can ask about the firewall the first time a program path listens. Unpacking another version elsewhere can prompt again. `listener.firewall` reports Windows Firewall's answer for the running executable and port when available. An allowance for some peers is not proof that a particular phone can connect.
- A paired phone can do nearly everything Coy can do, including use a terminal. Removing it closes its connections and discards queued calls. Work already running can finish. See [Use Coy from an Android phone](../phone.md).
- Signing the APK needs a keystore the owner keeps. An APK signed with another key cannot replace the installed app.
