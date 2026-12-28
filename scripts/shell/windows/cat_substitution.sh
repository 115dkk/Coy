# Let an external cat open a process substitution.
. ../lib.sh || exit 1
actual=$(cat <(printf 'one two'))
check status "$?" 0
check contents "$actual" 'one two'
ok
