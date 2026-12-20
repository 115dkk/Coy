---
status: accepted (2026-12-20)
---

# Coy is a separate product that installs beside Mixdog

Renaming strings alone would leave Coy updating itself into Mixdog (the core polls npm `mixdog/latest` and downloads from `tribgames/mixdog` releases, which 39 non-test files hardcode) and attaching to an installed Mixdog's daemon through the shared discovery folder, locks and keychain service. Coy therefore collects every user-visible identity into one **Brand** module and changes them together, in this order: the update source first, then the shared identities, then a data import, while internal crate names follow a separate policy.

## Decisions

1. **Update source:** `115dkk/coy` releases; the npm name `coy` is taken, so a scoped name such as `@115dkk/coy` is checked at publication.
2. **Shared identities move together:** binaries `coy`, `coyd`, `coy-askpass`; data folder `~/.coy`; environment prefix `COY_`; keychain service `coy`; discovery folder `$TMPDIR/coy-<uid>`; lock folders; URL schemes `coy://` and `coy-media://`. `MIXDOG_*` variables are not read as fallbacks, so both products can run side by side.
3. **Data import by copy:** on first run Coy offers to import `~/.mixdog`, copying through a new step in the existing `mixdog-migrate` framework (journaled, resumable). It never moves Mixdog's data. A project's `.mixdog/` folder is read only when `.coy/` is absent and is never modified.
4. **Internal names:** Apache-2.0 §6 only forces user-facing names. Crate and folder names (`mixdog-*`) stay until a scripted rename driven by one mapping table, which can also rewrite upstream patches so cherry-picks keep working. The rename runs once upstream has been dormant for months or nothing is left to pick.

## Consequences

The roughly 590 scattered `MIXDOG_*` names and at least five `env_flag` helpers collapse into one Brand accessor while the prefix changes. The upstream Google OAuth client, signing certificates and self-hosted runners compiled into or used by today's build must be replaced; that work belongs to the release and CI design.
