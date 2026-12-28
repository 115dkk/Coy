# Prefer the supplied Unix tools to the Windows find and sort commands.
. ../lib.sh || exit 1
mkdir tree && touch tree/leaf || exit 1
check find "$(find tree -name leaf -print)" tree/leaf
check sort "$(printf '10\n2\n' | sort -n | head -1)" 2
ok
