# awk sums a field and ends its lines as scripts for Bash expect.
. ../lib.sh || exit 1
check sum "$(printf 'a 1\nb 2\n' | awk '{sum += $2} END {print sum}')" 3
check lines "$(printf 'x 1\ny 2\n' | awk '{print $1}' | while IFS= read -r l; do printf '<%s>' "$l"; done)" '<x><y>'
ok
