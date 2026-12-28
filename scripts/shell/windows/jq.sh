# Keep binary jq output free of carriage returns in a substitution.
. ../lib.sh || exit 1
check value "$(printf '{"a":"한글"}' | jq -br .a)" 한글
ok
