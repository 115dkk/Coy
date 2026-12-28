# Evaluate arithmetic expressions and a C-style loop.
i=5
echo $((i**2 % 7)) $((i<<2|1)) $((i>3?10:20)) $((16#ff)) $((010))
((i+=3))
echo $i
for((j=0;j<3;j++))
do
  printf '%d ' "$j"
done
echo
let "k=i*2"
echo $k
((0)) || echo zero
echo $((RANDOM>=0))
