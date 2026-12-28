# Search below a directory recursively.
. ../lib.sh || exit 1
mkdir -p tree/dir || exit 1
printf 'first\nneedle\n' > 'tree/dir/a b'
check match "$(grep -rh needle tree)" needle
ok
