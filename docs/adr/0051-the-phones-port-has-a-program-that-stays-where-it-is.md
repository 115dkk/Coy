---
status: accepted (2026-12-28)
---

# On Windows the phone's port has a program that stays where it is

The owner updated Coy on Windows from afar, and was locked out: the firewall had the new version down as blocked. Windows keeps the rules of its firewall by the full path of a program, and an installed Coy has a folder for each version (ADR 0028). The core opened the port for phones itself, so Windows took each version for a new program. It asks then, and somebody has to be there. If the question is closed, rules that block are written, and [a rule that blocks wins over every rule that allows](https://learn.microsoft.com/en-us/windows/security/operating-system-security/network-security/windows-firewall/rules). For somebody who is no administrator that happens whatever they answer.

## Decisions

1. **The port belongs to `coy-port.exe` in the home of the installation,** beside the starter and outside `versions`. Its path never changes, so what a person has once allowed holds for every later version.
2. **It does one thing.** It listens where the core tells it to, and hands each connection over to the core, as a socket and not as bytes (`WSADuplicateSocketW`). The core sees the real address of the phone, which its rules for strangers and for other networks need, and nothing is copied on the way. TLS, limits and everything that is said stay in the core. It opens no file, starts no program, and ends when the core ends.
3. **Each version brings its own and puts it in place** when it opens the port. A program that runs cannot be replaced on Windows, but it can be moved aside. In a home for all accounts only the setup can write, and does it.
4. **The two greet each other with a version of their protocol.** If they do not understand each other, or the program cannot be put in place or started, the core listens by itself as before. Then Windows asks once more, which is better than no port at all.
5. **Everything else that the core opens stays with `coyd`.** To find a way in from other networks it asks the router over UDP. If Windows ever blocks `coyd` for that, the rule is not about the program that phones reach.

A Coy that was unpacked by hand has no home, and listens as before. So does Coy on Linux, where no firewall goes by the path of a program.

## Considered

- **One rule for the port, made with an administrator's leave.** Installing for one account needs no administrator, and that is worth keeping. Microsoft's page does not say whether a rule for a port keeps the question away, and a rule that blocks the program would still win.
- **A rule for each new version, made by the update.** It needs an administrator each time, and an update from afar has none.
- **The core at a path that stays the same.** It finds a dozen things beside its own file, and an older core may still run while the newer one is put in place.
- **Bytes passed on by the program.** The core would see each phone come from its own computer.

## Consequences

The first version with this is a new program for Windows as well. It asks once more, for the last time, and somebody has to be at the computer for that update.

The rules for the older versions stay in Windows' list. They name files that are gone, and only an administrator can delete them.

The phone lab of a release lays the bundle out as an installed Coy, pairs a phone, allows the program, and has the core come back from the folder of another version with another build of `coy-port.exe`. The same path has to listen, the phone has to find the core, and the firewall has to have the rules that it had.
