# Wait for background jobs by pid and together.
echo one
(echo two; exit 3) &
p=$!
wait "$p"
echo "rc $?"
for i in 1 2 3; do
  (echo "j$i" > "j$i") &
done
wait
cat j1 j2 j3
sleep 5 &
k=$!
kill "$k"
wait "$k" 2>/dev/null
echo "killed $?"
