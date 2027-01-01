# Keep a sentinel after the last line: command substitution and the suite both hide some line endings.
. ../lib.sh || exit 1
printf 'one\r\ntwo\r\nred blue\r\nx \r\nmid\rdle\r\nlast\r' > in
check anchor "$(grep 'one$' in; printf .)" $'one\n.'
check exact "$(grep -x two in)" two
check word "$(grep -w 'blue$' in)" 'red blue'
check only "$(grep -bo 'blue$' in)" '14:blue'
check bytes "$(grep -b -B1 '^two' in)" $'0-one\n5:two'
# The initial 96 KiB read stops between CR and LF. Count both bytes, but match neither.
printf '%98303s\r\nnext\r\n' '' > split
check split "$(grep -bo 'next$' split)" '98305:next'
check empty "$(printf '\r\n\n\r\n' | grep -nb '^$')" $'1:0:\n2:2:\n3:3:'
check space "$(grep '[[:space:]]$' in; printf .)" $'x \nlast\r\n.'
check text "$(grep 'mid.dle' in)" $'mid\rdle'
check extended "$(egrep '^(one|two)$' in 2>/dev/null)" $'one\ntwo'
check fixed "$(fgrep -x one in 2>/dev/null)" one
check pipe "$(cmd /c echo hello | grep -x hello)" hello
# WinuxCmd's Rust matcher does not implement -P. Its PCRE2 matcher is still beside it.
check perl-regexp "$(printf 'xy\n' | grep -Po 'x(?=y)')" x
printf 'name = "a"\r\nversion = "1"\r\nname = "b"\r\nversion = "2"\r\n' > Cargo.lock
check lock "$(grep -A1 -E '^name = "(a|b)"$' Cargo.lock | paste - -)" \
  $'name = "a"\tversion = "1"\nname = "b"\tversion = "2"'
printf 'x\0y\r\n' > binary
grep -I x binary >/dev/null
check binary "$?" 1
check force-text "$(grep -ac 'y$' binary)" 1
ok
