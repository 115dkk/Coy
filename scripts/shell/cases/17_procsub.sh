# Use process substitutions as files and redirections.
diff <(printf 'a\nb\n') <(printf 'a\nc\n')
echo "rc $?"
while read -r l
do
  n=$((n+1))
done < <(printf '1\n2\n3\n')
echo $n
echo hi > >(tr h H)
wait "$!"
paste <(echo 1) <(echo 2)
