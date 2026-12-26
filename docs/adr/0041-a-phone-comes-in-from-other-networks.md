---
status: accepted (2026-12-26); carries out the reach modes of ADR 0003 over the gateway of ADR 0023
---

# A phone comes in from other networks once the person has opened the way

Until now a phone reaches the computer in the same network only: the door turns every other address away before TLS, and the phone knows only the addresses of the QR code. [ADR 0003](0003-direct-remote-connections-without-a-developer-relay.md) had decided how it goes further, and nothing of it was built. The owner asked for it on 2026-12-26, with the app on their own phone.

## Decisions

1. **It is a switch of its own, and off at first.** To let a phone in from the home network and to open a port to the Internet are two different things. The switch stands below the other one on the page Phone, and the page says what it does. It lies in `reach/settings.json`, which a phone cannot write.
2. **Three ways, as in the UAC Remote Controller**, whose crate `direct-network` comes in under [ADR 0004](0004-uac-crates-relicensed-to-apache-for-coy.md):
   - `auto`: a PCP lease from the router, then UPnP IGD. A mapping lasts 600 seconds and is renewed. That of another device is never overwritten: another port is taken then. Only Coy's own mapping is taken away again.
   - `forward <port>`: the person has forwarded a port themselves. The public IPv4 address comes from one of two public STUN servers.
   - `fixed <address>:<port>`: an address that the person knows. It may be a name, since many home routers give one that follows a changing address (ipTIME's `…iptime.org`, DuckDNS). The phone looks the name up itself.
3. **The door stays the same, and what it lets in depends on the way.** While the switch is on, connections of paired phones (`coy/1`, `coy-files/1`) are taken from everywhere. A pairing (`coy-pair/1`) is taken from the home network alone, whatever the switch says. Of the 32 places for sockets that have not proved a key yet, at most 16 go to addresses from outside, so that somebody who knocks from the Internet cannot keep the phone at home out. All other limits of ADR 0023 hold for them as well.
4. **The phone learns its ways from the computer, over the connection whose keys are pinned.** After each connection it asks `reach/ways`, and it hears `reach/ways/updated` while it is connected. An address is a hint; the key decides, as before. The phone keeps the addresses of the last answer beside the last one that worked, and dials them side by side, those of the home network first. A way from outside waits 200 ms for them: many routers answer at their outside address from inside as well, and a phone that came home would go round by it for good.
5. **The page says what is known, and no more.** `opening`, `open` with the address, and `closed` with the reason: no router that answers, the router refuses, the provider or a second router stands before it (the router's own address is private or in 100.64.0.0/10), no network. That a mapping stands does not prove that a phone gets through. So the page also says when a phone has last come in from outside, or that none has yet.
6. **IPv6** goes along where the computer has a global address: it is among the ways. Nobody asks the router's firewall to let the port through, since `direct-network` speaks PCP over IPv4 alone. Where the firewall lets nothing in, as most do, the way over IPv4 is the one that works.

## What does not work yet

- If the public address changes while the phone is away, it does not find the computer until it was home once. A name (`fixed`) helps.
- Behind a provider that shares one address among its customers (CGNAT) no way leads in. A VPN such as Tailscale does: its addresses are let in and stand among the ways already. A relay that the person runs themselves stays the plan of ADR 0003.
- The computer has to be awake.
- To ask the router by PCP to let IPv6 through.
- Some routers hide where a forwarded connection comes from, and then everybody from outside looks like the router. Such a connection counts as one from home: the page does not learn that a phone came in from outside, and the limit of 16 places does not hold for it. A pairing needs the code on the computer's screen and the comparison of the digits there, from wherever it comes.

## Considered

- **On at once with the first pairing.** Nobody expects a port to the Internet from scanning a code at home.
- **A server of ours that tells the phone the new address.** ADR 0003 excludes servers of the developers.
- **To write the address, encrypted, to a place that the person owns** (a gist, a file in the cloud). It would close the first gap. Later, if a name is not enough.
