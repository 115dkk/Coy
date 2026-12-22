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
- The setting is reached through the `setup` skill until Settings has a page for it. That page must come with a real answer about the resting computer, or its switch does nothing.
- Sub-agent sessions are not covered. The core archives a finished one after three days and deletes it after seven, as Mixdog does: they are the working notes of a session, whose own transcript holds their results.
- Upstream's tests of the two defaults differ in Coy, in `mixdog-core-config` and `compose/checkpoint_retention_tests.rs`.
