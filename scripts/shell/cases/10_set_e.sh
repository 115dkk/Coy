# Stop on an unhandled error, but not one tested by the caller.
set -euo pipefail
f() { false; echo 'not reached'; }
if false; then :
fi
false || echo ok1
x=$(false || echo ok2)
echo "$x"
! true
echo ok3
( set +e; false; echo ok4 )
f
echo never
