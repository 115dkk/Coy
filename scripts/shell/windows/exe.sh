# Pass quoted arguments through a .exe and preserve its nonzero status.
. ../lib.sh || exit 1
actual=$(node.exe ../argv.cjs '한글 a b' 'say "hi"' '50%' 'a&b')
status=$?
check argv "$actual" '["한글 a b","say \"hi\"","50%","a&b"]'
check status "$status" 37
ok
