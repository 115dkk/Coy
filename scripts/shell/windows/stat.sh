# stat tells of a file without opening its contents, so it tells the same of one that another program has for itself. Opened for its contents, it
# had another number and one name only, and a virus scanner would read each file before stat went on.
. ../lib.sh || exit 1
printf 12345 > a && ln a b || exit 1
free=$(stat -c '%h %s %i %F' a)
check told "${free%% *} ${free##* }" '2 file'
check help "$(stat --help | head -n 1)" 'Usage: stat [OPTION]... FILE...'
hold='$file = [IO.File]::Open("$PWD\a", "Open", "Read", "None"); & $env:STAT -c "%h %s %i %F" a; $file.Close()'
check in_use "$(STAT=$(cygpath -w "$(command -v stat)") powershell.exe -NoProfile -Command "$hold" | tr -d '\r')" "$free"
ok
