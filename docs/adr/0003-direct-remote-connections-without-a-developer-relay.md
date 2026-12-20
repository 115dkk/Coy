---
status: accepted (2026-12-20); media transport needs a spike; the "Kept" line for the end-to-end layer and the stream core is superseded by ADR 0010
---

# Phones reach the PC directly; the developer relay is removed

Upstream's remote control runs through one developer-operated VPS: pairing codes, signaling, TURN, APNs/FCM/Web Push, the webhook tunnel (bodies visible in plaintext), feedback mail and the phone UI itself are all served from it, its pairing has no out-of-band key check, and per-device keys are switched off. Coy deletes the relay (`apps/relay`, `mixdog-relay`, coturn and the relay deploy workflows) and adopts the connection conventions of 115dkk's UAC Remote Controller: the daemon accepts the phone itself on one fixed TCP port, exposes three reach modes, and hands the phone only signed address lists over mutually pinned TLS. iOS and macOS are no longer supported.

## The conventions

- **Embedded listener** on a fixed internal port; the PC's own leg joins over loopback, so no NAT hairpin is needed; the firewall rule covers this program on the private profile only.
- **Reach modes**, persisted as one canonical line: `auto` (a PCP lease, then UPnP IGD; 600-second mappings renewed; other devices' mappings never overwritten), `forward <port>` (the user's port forward; the public IPv4 comes from two public STUN servers) and `fixed <ip:port>` (a static or VPN address).
- **Signed address lists** reach the phone only over pinned TLS; the phone dials every candidate at once and keeps the first pinned connection.
- **DNS-SD** rediscovers the PC on the same network; what it finds is a hint, never a route.
- **Pairing**: QR plus a six-digit comparison code built by commit-then-reveal; per-device keys on.
- **CGNAT**: a standalone relay the user runs themselves, which forwards ciphertext only.

## Consequences

- Kept, because they are carrier-agnostic: the end-to-end encryption layer, the stream core (repair and resume), the daemon's WebRTC live view and the Windows screen and secure-desktop stack. (Superseded by ADR 0010 for the end-to-end layer and the stream core.)
- Push becomes one steady connection per PC held by an Android foreground service (optionally a UnifiedPush distributor the user picks). Webhooks arrive on the PC's own reachable port or a tunnel the user chooses. Feedback goes to GitHub issues. The paired PC tells the phone about updates.
- **Media needs a spike:** live video today falls back to TURN on the relay box. The plan is frames over the pinned TCP channel through the stream core as the baseline that always works, upgraded to WebRTC with STUN-only ICE over a mapped UDP port when UDP reaches. Measure latency and frame rate on LTE first.
- The UAC crates come in under ADR 0004.
