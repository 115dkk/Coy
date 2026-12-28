# Sum a field with awk.
. ../lib.sh || exit 1
check sum "$(printf 'a 1\nb 2\n' | awk '{sum += $2} END {print sum}')" 3
ok
