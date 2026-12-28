# Trace commands only while xtrace is on.
{
  set -x
  declare -i q=2+3
  until [ "${n:=0}" -ge 2 ]; do
    n=$((n+1))
    [ "$n" = 1 ] && continue
    echo "traced $q"
    break
  done
  set +x
  echo untraced
} 2> trace
grep -c 'echo .*traced' trace
