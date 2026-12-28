# Drain a large pipe and let a consumer close it early.
seq 1 20000 | while read -r l
do
  c=$((c+1))
  [ "$c" = 20000 ] && echo "last $l"
done
x=$(seq 1 20000)
echo "${#x}"
seq 1 100000 | head -1
yes | head -2
printf '%s\n' "$x" | tail -1
