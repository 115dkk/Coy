# Keep locals scoped to a function and update a caller through a nameref.
f() {
  local a=1 b
  b=$(echo "$1")
  local -r c=3
  echo "$a $b $c $#"
  return 5
}
a=out
f hi there
echo "$? $a"
function g { echo "${FUNCNAME[0]}<${FUNCNAME[1]}"; }
h() { g; }
h
n() { local -n r=$1; r=changed; }
q=old
n q
echo "$q"
