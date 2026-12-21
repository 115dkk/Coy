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

## Amended during implementation (2026-12-21)

The first step, the update source and the other upstream sources, is in. What it settled:

- **The Brand module** is the crate `mixdog-brand`. It holds the product name, the repository `115dkk/coy` and the addresses built from it (home page, issues, releases, the release listing of the GitHub API) and the user agent `coy/<version>`. The shared identities join it in the second step.
- **No updater.** Coy ships archives (ADR 0014), so the core never installs a version. Its check reads the release listing of `115dkk/coy`, takes the greatest `v<semver>` tag that is not a draft (pre-releases count, since every release is one) and compares it with the program's own version, not with a `package.json` beside the program, which an archive does not have. Where a version would be installed, the core says where to download it. The npm installer is deleted: it installed the npm package `mixdog`, which is upstream Mixdog.
- **No server of the upstream developer by default.** The relay address defaulted to upstream's relay (`wss://192-255-139-161.sslip.io`) for phone pairing, the webhook tunnel and feedback. Now only an address the person names in the relay variable enables a relay, as ADR 0003's standalone relay. Without one, feedback points to a new GitHub issue.
- **SSH server bundles** come from `115dkk/coy` releases. None carries them yet; the release workflow adds them, and until then an install over SSH fails as for any missing asset.
- **Upstream named to other services** now names Coy: the repository a person may star on GitHub, OpenRouter's attribution headers and the contact of the PC's Web Push identity.
- **Still upstream's, on purpose:** the graph binary, the Postgres runtime and the voice runtime the core downloads are upstream release assets pinned by SHA-256. They move to assets Coy's release workflow builds, with the release work.
- **The Google OAuth client:** Coy's CI holds no Google client secrets, so Coy builds embed no client and the built-in Google sign-in is unavailable. A person's own client still works.

