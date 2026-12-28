# Open a Windows directory and run a program through C:\Windows\System32.
. ../lib.sh || exit 1
dir='C:\Windows\System32'
cd "$dir" || exit 1
[ -f hostname.exe ]
check file "$?" 0
"$dir\hostname.exe" >/dev/null
check run "$?" 0
ok
