# What begins with a slash and is no path of Windows reaches a program of Windows as it is typed.
. ../lib.sh || exit 1
args() { node.exe ../argv.cjs "$@"; }
check route "$(args /api/v1 /repos/a/b /)" '["/api/v1","/repos/a/b","/"]'
check option "$(args --name /prod/db --base=/api -subj /CN=x/O=y)" '["--name","/prod/db","--base=/api","-subj","/CN=x/O=y"]'
check switches "$(args /F /PID 12 /nologo /m)" '["/F","/PID","12","/nologo","/m"]'
check pattern "$(args '/foo\.bar/' '/x/y')" '["/foo\\.bar/","/x/y"]'
check folder "$(args /usr/lib /bin/sh /home/me)" '["/usr/lib","/bin/sh","/home/me"]'
check doubled "$(args //c //server/share)" '["/c","//server/share"]'
check variable "$(ROUTE=/api/v1 node.exe -p process.env.ROUTE; :)" /api/v1
ok
