# Exchange a line with a named coprocess.
coproc C {
  while read -r line; do
    echo "echo:$line"
  done
}
echo hi >&"${C[1]}"
read -r reply <&"${C[0]}"
echo "$reply"
exec {C[1]}>&-
wait
