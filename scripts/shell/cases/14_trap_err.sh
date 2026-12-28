# Inherit the ERR trap in a function and identify the failing command.
set -eE
trap 'echo "err line $LINENO: $BASH_COMMAND"' ERR
g(){ false; }
echo a
g
echo never
