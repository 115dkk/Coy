# /tmp is one folder for the shell and for each tool, also when a script sets TMPDIR.
d=/tmp/coy-suite-$$
mkdir -p "$d/in" && echo one > "$d/a" && printf 'two\n' > "$d/in/b"
cat "$d/a"
cp "$d/a" "$d/c" && mv "$d/c" "$d/in/c"
find "$d" -type f | sort | sed "s|^$d/||"
grep -r . "$d" | sed "s|$d|D|" | sort
awk '{ print FILENAME ": " $0 }' "$d/a" | sed "s|$d|D|"
awk -v out="$d/out" 'BEGIN { print "written" > out }' && cat "$d/out"
awk -v file="$d/a" 'BEGIN { getline line < file; print line }'
echo '{ print "p", $0 }' > "$d/p.awk" && awk -f "$d/p.awk" "$d/a"
echo '{"n":[1]}' > "$d/j" && jq -c .n "$d/j"
echo .n > "$d/f" && jq -c -f "$d/f" "$d/j"
jq -nc --slurpfile s "$d/j" '$s'
jq -n --rawfile r "$d/a" '$r'
export TMPDIR="$d/in"
echo later > "$d/later" && cat "$d/later"
wc -l < "$d/later" | tr -d ' '
echo teed | tee "$d/teed" && head -1 "$d/teed"
f=$(mktemp) && echo made > "$f" && cat "$f"
ls "$d/in" | grep -c tmp
[ "$(dirname "$d/a")" = "$d" ] && echo same
rm -r "$d" && [ ! -e "$d" ] && echo gone
