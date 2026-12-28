# Search, count and edit a generated tree of source files.
mkdir -p x/s
for i in $(seq 1 30)
do
  echo "line $i foo" > "x/s/f$i.txt"
done
cd x && grep -r "foo" . | sort -t'f' -k2 -V | head -3
find . -name '*.txt' -print0 | xargs -0 wc -l | tail -1
cd - >/dev/null
sed -n '1,2p' x/s/f1.txt
awk '{s+=$2} END{print s}' x/s/*.txt
sed -i 's/foo/bar/g' x/s/f1.txt && cat x/s/f1.txt
