---
status: accepted (2026-12-20); supersedes the "Kept" line of ADR 0003 for the end-to-end layer and the stream core
---

# Reach connections rely on device-pinned TLS alone

ADR 0003 kept upstream's end-to-end encryption layer and stream core "because they are carrier-agnostic". A sweep of `mixdog-remote` (2026-12-20) found otherwise. The end-to-end identity is one P-256 key and one 32-byte pairing secret for the whole PC, sealed to every claimant, and with `DEVICE_KEYS` off nothing cryptographic tells one phone from another (`src/e2ee/handshake.rs`, `src/lib.rs`). Only the sans-IO pieces of the stream core (sender, receiver, path, frame, control) are carrier-agnostic; its coordinator treats the relay as the always-present carrier and the only signalling lane (`src/transport/coordinator.rs`). The owner chose on 2026-12-20 to replace both: each Reach connection is TLS with both certificates pinned at the pairing ceremony, one certificate per device, and protocol 2 runs over WebSocket inside it.

## Rules

- The device's certificate is the connection's principal, so revoking an association rejects that device at the Remote gateway.
- Phones keep the Relay origin, so the method table (438 methods open to it) does not change. The origin's internal name stays until the scripted rename (ADR 0007).
- Resuming after a network change uses protocol 2's own reconnect: subscriptions resume with `resumeFrom`, and mutations are reconciled with `op/status{fence:true}` (`mixdog-app-server-client`).

## Consequences

- **Deleted:** `mixdog-remote/src/e2ee/`, the stream core's coordinator and session (the relay carrier), `leg/`, `media/` (the relay media lane), relay pair codes and relay push.
- **Kept:** the WebRTC live view (its signalling already runs on protocol 2 as `browser/webrtcSignal`), screen capture and the secure desktop.
- **New cost:** a binary-frame lane on Reach connections in `mixdog-app-server-transport` and `mixdog-app-server-client`, for transfers, attachments and JPEG frames. Today only host-role connections send binary frames.
- **Revisit if** a carrier without TLS becomes the main lane again (for example WebRTC data channels), or spike S7 finds gaps that protocol 2's resume does not cover.
