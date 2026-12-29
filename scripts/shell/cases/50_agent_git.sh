# A change looked at, committed and undone, as an agent does it.
export GIT_AUTHOR_NAME=a GIT_AUTHOR_EMAIL=a@x GIT_COMMITTER_NAME=a GIT_COMMITTER_EMAIL=a@x GIT_PAGER=cat
export GIT_AUTHOR_DATE='2026-01-01T00:00:00Z' GIT_COMMITTER_DATE='2026-01-01T00:00:00Z'
git init -q -b main . && git config core.autocrlf false
printf 'one\ntwo\n' > f && git add -A && git commit -qm "$(cat <<'MSG'
feat: first

With "quotes" and $signs
MSG
)"
git log -1 --format=%B | head -3
printf 'one\n2\n' > f; echo new > g
git status -sb
git diff --stat | tail -1
git diff -U0 | grep '^[+-][^+-]'
git stash -q -u && git status --porcelain | wc -l | tr -d ' ' && git stash pop -q
git checkout -q -- f && cat f
git ls-files | xargs wc -l | tr -s ' '
cd "$(git rev-parse --show-toplevel)" && git rev-list --count HEAD
