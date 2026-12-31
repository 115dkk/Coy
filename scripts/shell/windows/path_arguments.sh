# What is a path of Windows reaches such a program in the form that it can open.
. ../lib.sh || exit 1
args() { node.exe ../argv.cjs "$@"; }
check drive "$(args /c/Windows /c/ -I/c/inc --dir=/c/x)" '["C:/Windows","C:/","-IC:/inc","--dir=C:/x"]'
check null "$(args /dev/null)" '["nul"]'
check list "$(args /c/a.jar:/c/b.jar)" '["C:\\a.jar;C:\\b.jar"]'
check volume "$(args -v /c/Users/me:/work -v /c/x:/w:ro)" '["-v","C:/Users/me:/work","-v","C:/x:/w:ro"]'
echo here > /tmp/coy-path-$$
check tmp "$(node.exe -p 'fs.readFileSync(process.argv[1], "utf8").trim()' /tmp/coy-path-$$)" here
rm /tmp/coy-path-$$
check cmd "$(cmd /c echo hi | tr -d '\r')" hi
check escaped "$(cmd //c echo hi | tr -d '\r')" hi
check untouched "$(MSYS_NO_PATHCONV=1 node.exe ../argv.cjs /c/Windows)" '["/c/Windows"]'
ok
