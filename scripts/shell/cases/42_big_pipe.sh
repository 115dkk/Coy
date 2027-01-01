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
# A reader that has enough ends the tool before it without a word, as SIGPIPE does.
seq 200000 | grep 1 | head -1
echo "${PIPESTATUS[*]}"
seq 200000 | sed p | head -1
echo "${PIPESTATUS[*]}"
