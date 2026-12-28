---
status: accepted (2026-12-25). The owner asked for the guard on 2026-12-24, for the time before the first stable version; it is there from 0.1.0 on
---

# An update keeps what a person has, and the release is held against that

Coy brings itself up to date (ADR 0028), and since 0.1.0 its versions rise (ADR 0014). So a change reaches people who did not ask for it, with weeks of conversations and settings. The owner had seen upstream break such things without a word, and asked on 2026-12-24 for something in the code that keeps Coy from it: "a todo for now, since development itself has to go on breaking things, but it has to be there around the first proper release".

A rule in a document does not do that. Most of the core is upstream's, comes in by the hundred commits, and says in no title what it changes in a home. So the programs are asked.

## Decisions

1. **The promise.** A newer Coy opens the home of every version from 0.1.0 on: conversations with all that is in them, settings, instructions, agents, permissions. An old conversation goes on, and its model still reads what was said. And whoever goes back to the version before (ADR 0028) finds everything there, also what was said meanwhile.
2. **It is tried with the released programs, not with stored files.** `scripts/check-update-keeps.mjs` takes the last release and 0.1.0 from GitHub. Each makes a home by being used: three conversations with tools, one of them archived, and settings of each kind. Every question about the home that needs no parameters is put to the older core, and again to it after a restart, to the newer core, and to the older one after that. What differs after a mere restart is no finding. A stored home would age: it would hold what somebody thought of once, and nobody would make it anew.
3. **The questions come from the table of methods** and not from a list, so a new part of the settings is asked about as soon as a release has it.
4. **What is there besides is no finding.** A newer version may tell more. It may not tell less, or something else.
5. **A change that is meant stands in `scripts/update-changes.json`** with the last version before it, the path of the answer and the reason. It holds for homes from before that version alone. Whoever writes a line there has decided that people lose or see changed what the line says, and the pull request says so in its title with a `!`.
6. **When.** In a pull request that changes the core (`core-entry` in `ci.yml`, on Linux) and in every release on both systems, before anything is published.

## Amendment, 2026-12-28: the phone and the desktop

The phone can now renew itself (ADR 0050). Android will not replace an APK with one signed by another key, and CI's emulator cannot run the released arm64 APK. The core cannot answer for what the desktop keeps on its own either. So here we keep records. `KeptTest`, the phone library's `tests/kept.rs` and the desktop's `src/drafts/kept.rs` use the stores, save what they wrote and ask what they hold. Each recorded home is opened afresh and must say at least what it said before. The tests also compare the files, keys and types written today with the newest record, so it cannot quietly age. Two records made after the same release are one: only the later one can reach a person.

The desktop records its preferences, including windows, session and new task tabs, workbench settings, answers to notices, site engines and updates. It also records drafts with their attachments and the installation's `state.json`. To try going back (ADR 0028), it reads files with extra fields and saves them again. The known values must stay. Unknown keys at the top of the preferences, in the workbench and in the installation state survive a save. Those tried in fonts, updates, the last window, site engines and drafts do not.

## What it does not see

- A real desktop installation or rollback, open workbench documents held only in memory, or temporary copies picked for a page.
- On the phone, what the script never uses, Android's Keystore and grants to read other apps' files, and what a real installation or a return to an older APK would do.
- A part of the home that no question without parameters tells of, such as memory's database or the media library.
- That a conversation reads well: the text and the state are compared, not the screen.
- Losses that take time, for instance what a clearing up after 30 days takes along.
