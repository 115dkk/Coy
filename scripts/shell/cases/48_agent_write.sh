# Files written from the command line: heredocs with code in them, appended, and compared.
cat > app.js <<'JS'
const name = `world ${1 + 1}`;
console.log("it's", name, '\n', /\d+/.test("a1"));
JS
cat >> app.js <<JS
// $((2 * 21)) and \$HOME stay
JS
cat -n app.js
cat > data.json <<'JSON'
{ "이름": "값", "list": [1, 2, 3] }
JSON
jq -r '."이름", (.list | add)' data.json
jq '.list += [4] | .list | length' data.json > n && cat n
tee one two <<< "both" > /dev/null; cat one two
printf '%s\n' "back\\slash" 'dollar $x' "quote\"s" | cat -A
{ echo first; echo second >&2; } 2>&1 | sort
diff <(printf 'a\nb\nc\n') <(printf 'a\nB\nc\n') | head -4
