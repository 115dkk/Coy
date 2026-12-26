---
status: accepted (2026-12-23)
---

# The work pane belongs to a folder and shows documents

Coy's desktop showed the conversation and nothing of the work itself. Whoever wanted to read a file, look at the changes or run a command left Coy for an editor and a terminal. Mixdog has these in dock panes beside its sessions, bound to the session.

## Decisions

1. **Two places, each with one task.** The side panel at the left shows lists to choose from: sessions, files, a search, changes, pull requests. The work pane at the right of the conversation shows documents in tabs: a file, a diff, a terminal, a pull request, later a web page. Nothing else opens a pane of its own.
2. **Both belong to the folder, not to the session.** Two sessions in one folder work on the same files, so they share the tree, the changes and what is open. A session of another folder brings its own pane back as it was left. What decides whether two folders are one is `project.rs`, as for the list of sessions.
3. **A document is known by a key** (`DocumentKey`): the file, what a diff compares, a terminal's id. Opening a key that is open shows that tab. Nothing in the frame assumes that a document has a path, since a terminal has none and a web page will not.
4. **A single click looks, and a double click keeps.** What is opened to look at stands in one preview tab, which the next one replaces. An edit, a double click or a second opening gives it a tab of its own. Without this, walking through a list of changes leaves twenty tabs behind.
5. **The inside of the pane is the Kit's dock, with Coy's own tab strip** (ADR 0015, decision 2). The Kit's strip closes a tab without asking its content. Every way to close a document, the window's own cross among them, asks the document first, one after another, also those of a folder that is not shown.
6. **A terminal that has the focus keeps its keys.** Ctrl+W deletes a word there and Tab completes one. Coy keeps only Ctrl+Shift with anything, Ctrl+Tab, Ctrl+`` and the size of the text, which other terminals do not pass on either. This is one rule in the table of shortcuts (``keys.rs`) with a test, not a list of exceptions.
7. **Files are read and written by the core** (`projectFs/*`, `fs/watch`, `git/*`), never by the desktop. A write carries the text it replaces, and the core refuses it when the file says something else by then. The same views can later show a folder of another computer.
8. **What is not on the screen does not work.** A document or a view that is hidden ends its watches and timers and reads anew when it is shown. There is one watch in the core for each folder, whoever looks at it.
9. **What somebody has typed and not saved outlives what happens to the file.** Git, a replacement in many files, another program and the file tree all change files that are open here. An open file without unsaved text follows them. One with unsaved text keeps it and says that the disk says something else. What works on many files at once (commit all, replace all) asks first whether to save, and leaves such files out otherwise. When a file is moved onto one with unsaved text, that text goes on in a tab without a file.
10. **Coy's own mark in a project is not the person's change.** `.coy/project.id`, which the core writes to know a project again, counts as ignored everywhere (the tree, the search, the changes, "commit all") unless Git already tracks it.
11. **The keys are always somewhere.** When what had them goes away, they go to the side view, the pane or the message field, whichever is next to it, because without a focus no shortcut of a view works.
12. **A prompt that was begun outlives the window.** What stands in a message field, with what is attached to it, is written to `desktop-drafts/` in Coy's home a moment after the last key and when the window closes (`drafts.rs`), one draft for each session and one for each new task of a folder. It is the person's own text: only their account can read it, it never lies in the project, and the core does not hear of it before it is sent. It goes when it is sent, emptied, or its session is deleted.
13. **What the core refuses is told by its code** (`fs.rs`, `changes_view/git.rs`), in the person's language and with what to do next. The core's own English stands below that as a detail, and only where the code says nothing more than that it failed (`COMMAND_FAILED`, `io`).
14. **What is left out is said.** A search names what it did not look in, a diff that cannot unfold its lines says why, and a line that is cut has a mark with the number of characters behind it.
15. **A pull request is a document, and Coy merges only what was seen.** The question before a merge names the request, the commit, both branches and the way, and when one of them is another by the time of the answer, nothing is sent. The commit goes with the answer, so GitHub refuses what was pushed in the last moment. A commit that comes after the person has seen another one is told of until they have looked at its files. After a change whose answer was lost, nothing is changed until the state was read. GitHub is asked only by the core with GitHub's own program `gh`, and Coy never sees a token. What others wrote there is shown and quoted, never followed: its links open only the person's browser and only on the web, its pictures are not loaded, and "Fix with Coy" writes a message that the person sends (`pulls/`).

## Consequences

- A window under 960 pixels shows the pane in place of the conversation, with a button to go back. The conversation never gets narrower than 420 pixels beside it.
- The parts (files, changes, terminal, search) are folders of their own under `workbench/`, which the frame knows only through `makers.rs`. The browser of ADR 0002 comes in as one more kind of document.
- Mixdog binds its panes to a session, so its screens do not carry over one to one. What it knows about the work itself (which paths Git names, how a diff is asked for) does.
- An approval that waits is not to be seen while the pane lies over the conversation. The core is told that the session is not on the screen, so it notifies.
- The Kit shapes a whole line anew after each edit, which takes seconds for a line of some megabytes. A file with a line of more than 20 000 UTF-16 units is therefore only shown, each such line up to its first 10 000, and copying gives all of it (`long.rs`).
- Git itself says what it ignores (`git/checkIgnore`), for the folders that are open in the tree. The desktop reads no `.gitignore`.
- Of a stash the core gives the patch and nothing else, and of a turn no pictures, so these diffs cannot be unfolded or show a picture.
- The number of changes on the rail keeps one `git/watch` for the folder that is shown, all the time.
- The core gives neither the names of commit statuses nor which checks are required. So some checks are only counted, with a link to GitHub, and why a rule forbids a merge is to be read there.
- GitHub allows an account so many requests in an hour, and each question starts `gh`. A request whose checks run costs about 200 starts in an hour with its list beside it, and a test holds that under 240 (`pulls/gh.rs`).
