# Look up associative array keys, including a key with a space.
declare -A m=([k1]=v1 ["a b"]=c)
m[z]=9
echo "${m[k1]} ${m["a b"]} ${#m[@]}"
for k in "${!m[@]}"
do
  echo "$k=${m[$k]}"
done | sort
[[ -v m[z] ]] && echo has
unset 'm[z]'
[[ -v m[z] ]] || echo gone
