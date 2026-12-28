# Keep spaced file names together between find and xargs.
. ../lib.sh || exit 1
mkdir tree || exit 1
printf 'found' > 'tree/a b'
check contents "$(find tree -type f -print0 | xargs -0 cat)" found
ok
