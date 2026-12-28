# Capture groups from inline and variable regular expressions.
s="feat(core): add x 123"
if [[ $s =~ ^([a-z]+)\(([a-z]+)\):\ (.*)\ ([0-9]+)$ ]]; then
  echo "${#BASH_REMATCH[@]} ${BASH_REMATCH[1]} ${BASH_REMATCH[2]} ${BASH_REMATCH[3]} ${BASH_REMATCH[4]}"
fi
re='rm[[:space:]]+-[rRf]+'
[[ "sudo rm  -rf /" =~ $re ]] && echo "blocked: ${BASH_REMATCH[0]}"
