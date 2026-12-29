# What summarises output: the first and last lines, columns, counts and sums.
printf 'b 2\na 10\nc 3\na 1\n' > t
sort t | uniq -c -w1 | awk '{print $1, $2}'
sort -k2 -n t | head -2
sort -k2 -rn t | cut -d' ' -f1 | paste -sd,
awk '{n[$1] += $2} END {for (k in n) print k, n[k]}' t | sort
tail -n +2 t | tac | nl | tr -s ' '
printf 'x,y\n1,2\n' | tr ',' '\t' | column -t
echo "path/to/file.tar.gz" | sed 's#.*/##' | cut -d. -f1
printf '%s\n' 10 9 100 | sort -n | tail -1
printf 'k=v\nz=w\n' | while IFS='=' read -r key value; do echo "$value:$key"; done
seq 5 | xargs -n2 echo
seq 3 | xargs -I{} echo "<{}>"
printf 'one\ntwo\n' | xargs -P2 -n1 sh -c 'echo done $0' | sort
yes | head -3 | wc -l | tr -d ' '
printf 'a b\n' | awk -F' ' '{printf "%s-%s\n", $2, $1}'
date -u -d @0 +%Y-%m-%dT%H:%M:%SZ
