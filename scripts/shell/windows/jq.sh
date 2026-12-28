# jq ends its lines as scripts for Bash expect, without being told to.
. ../lib.sh || exit 1
check value "$(printf '{"a":"한글"}' | jq -r .a)" 한글
check lines "$(printf '["x","y"]' | jq -r '.[]' | while IFS= read -r l; do printf '<%s>' "$l"; done)" '<x><y>'
ok
