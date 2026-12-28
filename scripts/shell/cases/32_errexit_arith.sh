# Apply errexit to the value before a post-increment.
set -e
i=0
((i++)) || true
echo $i
j=1
((j++))
echo $j
k=0
((k++))
echo never
