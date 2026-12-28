# Read a Korean hook request on stdin and deny it with exit 2.
. ../lib.sh || exit 1
input=$(cat)
check command "$(printf '%s' "$input" | jq -br .tool_input.command)" 'echo 안녕'
check directory "$(jq -br .cwd <<< "$input")" 'C:\한글 폴더'
ok 2
