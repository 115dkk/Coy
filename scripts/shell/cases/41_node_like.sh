# Read structured data through jq and a tab-separated loop.
cat > data.json <<'EOF'
{"items":[{"n":"a","v":1},{"n":"b","v":2}]}
EOF
jq -r '.items[] | [.n, .v] | @tsv' data.json | while IFS=$'\t' read -r n v
do
  echo "$n -> $v"
done
total=$(jq '[.items[].v] | add' data.json)
echo "total=$total"
for n in $(jq -r '.items[].n' data.json)
do
  echo "it $n"
done
