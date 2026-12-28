# Split words and join arguments using IFS.
IFS=, read -ra p <<< "a,b c,,d"
echo "${#p[@]}|${p[1]}|${p[2]}"
s="x:y:z"
IFS=:
set -- $s
echo "$# $2"
unset IFS
j=$(IFS=-; echo "$*")
echo $j
v="a   b"
echo $v "$v"
