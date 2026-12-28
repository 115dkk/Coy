# Discard writes and read EOF on the null device.
. ../lib.sh || exit 1
echo discarded > /dev/null
check write "$?" 0
actual=$(cat /dev/null)
check read "$?" 0
check contents "$actual" ''
[ ! -f /dev/null ]
check device "$?" 0
ok
