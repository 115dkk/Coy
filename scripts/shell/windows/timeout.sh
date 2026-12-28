# Stop a slow child but return the status of a fast one.
. ../lib.sh || exit 1
start=$SECONDS
timeout 1 sleep 6
check expired "$?" 124
[ "$((SECONDS-start))" -lt 5 ]
check prompt "$?" 0
timeout 5 bash -c 'exit 3'
check returned "$?" 3
ok
