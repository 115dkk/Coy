# A missing check or an early exit must not count as success.
check() {
  if [ "$#" -ne 3 ] || [ "$2" != "$3" ]; then
    printf '%s: got <%s>, wanted <%s>\n' "$1" "$2" "$3" >&2
    exit 1
  fi
  checked=yes
}

ok() {
  [ "$checked" = yes ] || exit 1
  printf 'ok\n'
  exit "${1:-0}"
}
