# Keep exported variables and command-local assignments separate.
export A=1
B=2 env | grep -E '^(A|B)=' | sort
C=3
env | grep -c '^C='
unset A
echo "${A-unset}"
PATH="$PWD/bin:$PATH"
mkdir bin
printf '#!/bin/sh\necho mine\n' > bin/mytool
chmod +x bin/mytool
mytool
type -t mytool cd if
export -p | grep -c 'declare -x B='
env -i "PATH=$PATH" X=y sh -c 'echo $X'
