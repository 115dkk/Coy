# Run an executable script by its interpreter line.
. ../lib.sh || exit 1
printf '#!/usr/bin/env bash\nprintf "<%%s>" "$1"\nexit 6\n' > '한글 script'
chmod +x '한글 script' || exit 1
actual=$('./한글 script' 'a b')
check status "$?" 6
check arg "$actual" '<a b>'
ok
