# CLAUDE.md

Instructions for Claude Code sessions in this repository. Decisions are in `docs/adr/`, terms in `CONTEXT.md`, and test
and CI mechanics in `docs/testing.md`.

## Merging pull requests

- When a pull request's CI passes, merge it at once, without asking. The owner set this standing rule on 2026-12-20.
- "CI passes" means every check on the pull request's current head has finished as success or skipped. That covers
  `complete` (the aggregate of `ci.yml`) and, when the change starts them, `dependency-audit` and the `Pre-release`
  rehearsal. The pull request must also have no merge conflict. A failed, cancelled or pending check means not yet.
- Merge with a merge commit (`merge_method=merge`, "Create a merge commit"). Never squash or rebase.
  - An upstream merge keeps upstream's history as a parent only through a merge commit.
  - The commits CI tested stay on `main` with their hashes.
  - A pull request stacked on another one's branch keeps working.

  `git log --first-parent main` shows the history one pull request at a time.
- A pull request stacked on another one's branch is retargeted to `main` once the lower one has merged. It merges after
  its own CI passes.
- After a merge, watch the `main` run it starts until it ends, as for any push.

## Merging upstream Mixdog

- Bring upstream (`tribgames/mixdog`) in with `git merge`, never by cherry-picking or squashing. The next merge then
  starts from the last upstream commit merged.
- What Coy removed stays removed: the Electron desktop, the phone, the relay and upstream's workflows. Coy's ADRs win
  where an upstream change disagrees with them.
