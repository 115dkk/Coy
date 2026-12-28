# Index, append and slice an array with a hole.
a=(x "y z" w)
a+=(v)
echo "${#a[@]} ${a[1]} ${a[-1]}"
for i in "${!a[@]}"
do
  echo "$i=${a[$i]}"
done
unset 'a[0]'
echo "${a[@]:1:2}"
printf '<%s>' "${a[@]}"
echo
