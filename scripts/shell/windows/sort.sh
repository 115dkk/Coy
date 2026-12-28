# Sort numerically and discard duplicates.
. ../lib.sh || exit 1
check sorted "$(printf '10\n2\n2\n' | sort -nu)" '2
10'
ok
