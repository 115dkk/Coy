# Edit a file with sed in place.
. ../lib.sh || exit 1
printf 'old text\n' > 'a b'
sed -i 's/old/new/' 'a b'
check status "$?" 0
check edit "$(cat 'a b')" 'new text'
ok
