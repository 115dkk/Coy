# Let diff read two different process substitutions.
. ../lib.sh || exit 1
diff <(echo a) <(echo b) > changes
check different "$?" 1
diff <(echo a) <(echo a) > same
check equal "$?" 0
ok
