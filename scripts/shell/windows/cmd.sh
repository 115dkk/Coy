# Pass quoted arguments through a .cmd and preserve its nonzero status.
. ../lib.sh || exit 1
printf '@echo off\r\nnode.exe ../argv.cjs %%*\r\nexit /b %%errorlevel%%\r\n' > 'tool name.cmd'
actual=$('./tool name.cmd' '한글 a b' 'say "hi"' '50%' 'a&b')
status=$?
check argv "$actual" '["한글 a b","say \"hi\"","50%","a&b"]'
check status "$status" 37
ok
