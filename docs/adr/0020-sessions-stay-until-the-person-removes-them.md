---
status: accepted (2026-12-22)
---

# Sessions stay until the person removes them

Mixdog archives a session that was not used for 7 days, and deletes it for good 30 days after that. Both are on from the first start. Coy took the code over with the merge, but its desktop had no screen for either: an archived session was in no list, and nothing named the days.

Nothing was lost in Coy. The core runs these steps only while the computer rests, which it asks the desktop, and Coy's desktop answers that it does not know. An answer added later, for quiet notifications for example, would have started the deletions with no word to anybody.

## Decisions

1. **Neither step runs until the person turns it on.** The core's defaults are 0 days for both (`SESSION_AUTO_ARCHIVE_DAYS_DEFAULT`, `SESSION_AUTO_DELETE_DAYS_DEFAULT`). A conversation is the person's own work, and a program that removes it without being asked cannot be trusted with the rest.
2. **Days that an imported Mixdog config names are kept.** Mixdog stores no value that equals its default, so a config that names none may come from a person who chose exactly that. Coy then deletes nothing: a list that is too long can be shortened later, a deleted session cannot be brought back.
3. **Archiving is the person's own step,** in the menu of a session, and the archived ones have a list of their own from which a session comes back. Deleting for good asks first, in both lists.

## Consequences

- Sessions archived in Mixdog show up after an import. Before, they were copied and in no list.
- The days can be set through the `setup` skill, and nothing acts on them yet. A real answer about the resting computer and a page in Settings that shows the days come in one change, never the answer alone: a config from Mixdog may name days, and its old archives would be due at once.
- Sub-agent sessions are not covered. The core archives a finished one after three days and deletes it after seven, as Mixdog does: they are the working notes of a session, whose own transcript holds their results.
- Upstream's tests of the two defaults differ in Coy, in `mixdog-core-config` and `compose/checkpoint_retention_tests.rs`.

## Amended with the page and the answer (2026-12-22)

Settings, General, Sessions now shows the days for both steps and whether the copies of changed files go with a deleted session (`desktop.sessionAutoDeleteCheckpoints`). In the same change the desktop answers how long nobody has used the computer, so what is chosen there happens.

- **The core acts on the days at the next rest:** no input for 15 minutes anywhere on the computer, one look every 15 minutes, and at most 50 sessions a look. Days that came with a Mixdog config, or that the `setup` skill wrote, act from then on without a further question. The page shows them.
- **A deletion counts from the day of archiving, not from the day it was turned on.** Whoever chooses 7 days loses at the next rest what was archived longer ago. Mixdog's page says "or when this turned on"; the core has no such date. Its `enabledAt` is the first start of a core that knew the feature, or Mixdog's own, and only holds back what was archived before that. The page and the question before deletion is turned on both say so.
- **The question is asked once,** when deletion goes from never to some days, and not again for other days. Archiving asks nothing, because a session comes back from the archive.
- **The page reads the days from the core** (`config/read`) and not from the app feed, which leaves out a section that is too long: a page that shows "never" while sessions are deleted is the worst it could do.
- **A number that is too large would delete while the person works,** so every doubt ends in a smaller one or in none, and with none the core does nothing. Windows (`GetLastInputInfo`), X11 (the Sync extension's `IDLETIME`) and GNOME's Wayland session (`org.gnome.Mutter.IdleMonitor`) answer. Another Wayland session does not, and the page then says that nothing happens by itself. Two sources that look right are left out: the X server under Wayland, which sees the input of X11 windows alone, and `org.freedesktop.ScreenSaver`, which KDE answers in milliseconds where the specification says seconds, and not at all on Wayland. A Wayland client that asks to be told of a rest (`ext-idle-notify-v1`) would cover KDE, Sway and Hyprland.
