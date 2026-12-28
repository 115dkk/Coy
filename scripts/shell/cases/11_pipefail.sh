# Report pipeline failures and individual stage statuses.
set -uo pipefail
false | cat
echo "a $?"
true | false | true
echo "b $?"
grep -q zzz <<< abc | cat
echo "c $?"
echo x | cat | tr x y
ps=("${PIPESTATUS[@]}")
echo "${ps[*]}"
(exit 3) | (exit 4) | true
echo "${PIPESTATUS[*]}"
