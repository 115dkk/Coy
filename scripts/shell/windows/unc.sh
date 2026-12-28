# Open a file on the local drive through its UNC share.
. ../lib.sh || exit 1
check argument "$(node.exe ../argv.cjs '\\localhost\C$\Windows')" '["\\\\localhost\\C$\\Windows"]'
[ -f '\\localhost\C$\Windows\System32\hostname.exe' ]
check file "$?" 0
ok
