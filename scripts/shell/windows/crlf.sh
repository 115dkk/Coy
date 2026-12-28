# Read a CRLF script including keywords at the ends of lines.
. ../lib.sh || exit 1
printf 'a=1\r\nif true; then\r\n  echo "v=$a."\r\nfi\r\n' > crlf.sh
actual=$(bash crlf.sh)
check status "$?" 0
check value "$actual" 'v=1.'
ok
