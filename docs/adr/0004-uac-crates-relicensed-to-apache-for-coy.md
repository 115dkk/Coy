---
status: accepted (2026-12-20)
---

# The UAC network crates are relicensed to Apache-2.0 for Coy

The owner of 115dkk, sole author of the crates below in `115dkk/Windows_UAC_Remote_Controller` (GPL-2.0-or-later), relicensed them to Apache-2.0 for inclusion in Coy only: "UAC 크레이트는 Apache-2.0으로 재허가해도 됩니다. 어차피 115dkk는 저니까요! 단, 이 프로젝트에 한한 재허가입니다." (2026-12-20). This lets Coy take the reach and pairing code of ADR 0003 without changing its own licence.

## Scope and verification

- Crates: `direct-network`, `relay-service`, `secure-channel`, `framed-transport`, `windows-dns-sd`, `windows-port-owner`, `service-protocol`.
- The full UAC history (710 commits) was read on 2026-12-20: all 42 commits touching these crates come from the single 115dkk identity, and all 70 files carry only `SPDX-License-Identifier: GPL-2.0-or-later`, with no third-party copyright or "adapted from" notice.

## Consequences

- Copied files switch their SPDX header to `Apache-2.0` and keep a one-line provenance comment; `NOTICE.md` names the source repository and this grant.
- The copies inside Coy are Apache-2.0 for every recipient of Coy; the grant cannot restrict what those recipients do with them. The UAC repository itself stays GPL-2.0-or-later.
- If Coy switches to GPL-3.0-or-later (ADR 0005), the crates can also come in under their original GPL-2.0-or-later licence.
