# Feed a here string to a builtin and a program.
read -r a b <<< "one two three"
echo "$a|$b"
grep -o 't[a-z]*' <<< "one two three"
