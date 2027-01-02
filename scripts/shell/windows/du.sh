# du counts a file with two names once, also one that another program has for itself. Opened for its contents, it would count twice, and a
# virus scanner would read each file of a folder before du went on.
. ../lib.sh || exit 1
mkdir d && printf 12345 > d/a && ln d/a d/b || exit 1
free=$(du -sb d)
check once "${free%%[!0-9]*}" 5
hold='$file = [IO.File]::Open("$PWD\d\a", "Open", "Read", "None"); & $env:DU -sb d; $file.Close()'
check in_use "$(DU=$(cygpath -w "$(command -v du)") powershell.exe -NoProfile -Command "$hold" | tr -d '\r')" "$free"
ok
