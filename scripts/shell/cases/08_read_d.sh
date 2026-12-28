# Read up to a NUL or the end of a here document.
set -e
IFS= read -r -d '' json <<'EOF' || true
{"a": 1,
 "b": "x"}
EOF
echo "${#json}"
printf %s "$json"
printf 'a\0b c\0' | while IFS= read -r -d '' x
do
  echo "[$x]"
done
