# Pass quoted arguments through a .bat and preserve its nonzero status.
. ../lib.sh || exit 1
printf '@echo off\r\nnode.exe ../argv.cjs %%*\r\nexit /b %%errorlevel%%\r\n' > 'tool name.bat'
actual=$('./tool name.bat' '한글 a b' 'say "hi"' '50%' 'a&b')
status=$?
check argv "$actual" '["한글 a b","say \"hi\"","50%","a&b"]'
check status "$status" 37
ok
