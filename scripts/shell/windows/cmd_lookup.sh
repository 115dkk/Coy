# Find a batch command through PATH without writing its extension.
. ../lib.sh || exit 1
mkdir bin || exit 1
printf '@exit /b 17\r\n' > bin/coy-tool.cmd
export PATH="$PWD/bin:$PATH"
coy-tool
check status "$?" 17
ok
