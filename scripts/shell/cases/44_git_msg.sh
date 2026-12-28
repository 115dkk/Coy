# Pass a multiline message to Git without a second expansion.
export GIT_AUTHOR_DATE="2026-01-01T00:00:00Z" GIT_COMMITTER_DATE="2026-01-01T00:00:00Z"
git init -q . && git -c user.name=a -c user.email=b commit -q --allow-empty -m "$(cat <<'EOF'
Title: it's "quoted" (x)

Body `code` $HOME
EOF
)" && git log -1 --format=%B
git status --porcelain | wc -l
git rev-parse --abbrev-ref HEAD >/dev/null 2>&1
echo $?
