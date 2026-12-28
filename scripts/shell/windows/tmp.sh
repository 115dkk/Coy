# Create, reopen and remove a private file under /tmp.
. ../lib.sh || exit 1
file=$(mktemp /tmp/coy-XXXXXXXX) || exit 1
printf test > "$file" || exit 1
actual=$(cat "$file")
rm -f "$file" || exit 1
check contents "$actual" test
[ ! -e "$file" ]
check removed "$?" 0
ok
