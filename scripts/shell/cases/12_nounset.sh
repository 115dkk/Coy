# Reject an unset variable but allow an empty array.
set -u
echo "${a:-ok}"
arr=()
echo "n=${#arr[@]} ${arr[@]+"${arr[@]}"}"
exec 2>/dev/null
echo "$undefined_thing"
echo never
