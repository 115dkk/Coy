---
status: accepted (2026-12-30)
---

# A phone finds the folder of a task, and where a person worked is a project

The owner noticed on 2026-12-30 that a project could be set at the computer alone, and that nothing seemed to be kept of the projects that had
been worked in. The phone offered what the core has registered as projects. Coy's desktop registered none: it takes its list from the folders of
the sessions and never told the core of a folder. The same gap kept a phone from searching files in such a folder, because the core lets a paired
phone search registered projects only.

## Decisions

1. **A folder that a person starts a task in is a project.** The core registers it when the task starts, whether that was asked for at the
   computer or on a phone. What a schedule, a bot or a script starts registers nothing. The folders of the sessions from before join once, the
   fifty used last, without those that are gone and those that the person had removed.
2. **The marker comes with it.** A project gets `.coy/project.id`, which Git passes over (ADR 0024, decision 10), so what is remembered from now
   on belongs to the project and not to all of them. The home folder and the root of a drive are registered without a marker: every folder below would
   inherit it.
3. **The phone looks through the computer's folders.** Two calls of Coy's own answer that: where one can begin (the drives, and the person's home,
   desktop, documents and downloads, wherever the system has them), and which folders lie in one. They tell the names of folders and whether one is a
   repository, no files. What the system hides is left out. The parent comes with the answer, since a phone cannot know how the computer writes its paths.
4. **Choosing registers.** The button on the phone makes the folder a project at once, so that files in it can be named before the first task.
5. **The way through the folders.** The drives lie to the left behind a button. Back leads through the folders that the person came through and leaves
   without a choice at the first. That is not the same as the button for the parent folder, which is one more step of the way.
6. **A new folder can be made there** (added on 2026-12-31). A task that begins something new has no folder yet. The first line of the list asks for a
   name, makes one folder in the one that is open and goes into it. The core refuses names that Windows does not take on every system, so that a
   project can move, and it makes no chain of folders.

This changes ADR 0042, decision 7: a folder needs no dialog at the computer any more. What is added from a folder in the settings can use the same screen
later.

## Considered

- **The phone makes the list from the sessions, as the desktop does.** It holds the thirty newest sessions. Older projects would be missing, and
  a folder that is not registered still could not be searched.
- **`projectFs/browseDirs`.** Upstream's call has no drives and no parent, and lists what Windows hides. Changing its answer would part it from
  upstream.
- **A field for the path.** Nobody types from afar what the computer knows (ADR 0042, decision 5).

## Consequences

A drive that is a network or a card reader is listed by its letter alone, because asking it for its name can hang. Looking into it can still take long,
and then the phone says so. A phone sees the names of all folders that the person's account can open. It could start a task in any of them before.
