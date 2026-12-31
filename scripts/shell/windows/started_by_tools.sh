# A program of Windows that another tool starts gets its paths converted as well.
. ../lib.sh || exit 1
want='["C:/Windows/win.ini"]'
check timeout "$(timeout 20 node.exe ../argv.cjs /c/Windows/win.ini)" "$want"
check env "$(env A=1 node.exe ../argv.cjs /c/Windows/win.ini)" "$want"
check nice "$(nice -n 1 node.exe ../argv.cjs /c/Windows/win.ini)" "$want"
check xargs "$(echo /c/Windows/win.ini | xargs node.exe ../argv.cjs)" "$want"
check replaced "$(echo /c/Windows/win.ini | xargs -I{} node.exe ../argv.cjs {})" "$want"
check options "$(printf '/c/Windows/win.ini\0' | xargs -0 -r -n 1 -P2 node.exe ../argv.cjs)" "$want"
check route "$(echo x | xargs node.exe ../argv.cjs /api)" '["/api","x"]'
check find "$(find /c/Windows -maxdepth 1 -name win.ini -exec node.exe ../argv.cjs {} \;)" "$want"
check piped "$(find /c/Windows -maxdepth 1 -name win.ini | xargs node.exe ../argv.cjs)" "$want"
dir=/c/Windows
check stripped "$(find "$dir" -maxdepth 1 -name win.ini | sed "s|^$dir/||")" win.ini
printf x > "it's [a] file"
check quoted "$(find . -name 'it*' -print0 | xargs -0 node.exe ../argv.cjs)" "[\"./it's [a] file\"]"
echo x | xargs node.exe -e 'process.exit(9)'
check status "$?" 123
printf '@echo off\r\necho cmd %%1\r\n' > told.cmd
check batch "$(echo a | PATH="$PWD:$PATH" xargs told.cmd | tr -d '\r')" 'cmd a'
ok
