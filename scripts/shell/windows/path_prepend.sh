# Look up an executable by its stem after prepending a POSIX PATH entry.
. ../lib.sh || exit 1
mkdir bin || exit 1
node.exe -e 'require("fs").copyFileSync(process.execPath,"bin/local-tool.exe")' || exit 1
export PATH="$PWD/bin:$PATH"
actual=$(local-tool ../argv.cjs '한글 arg')
check status "$?" 37
check argument "$actual" '["한글 arg"]'
check inherited "$(printf keep | cat)" keep
ok
