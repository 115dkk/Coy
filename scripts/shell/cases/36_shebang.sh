# Run scripts with and without an interpreter line.
printf '#!/usr/bin/env bash\necho "script $1 $#"; exit 6\n' > s.sh
chmod +x s.sh
./s.sh "a b" c
echo $?
printf 'echo noshebang $1\n' > t.sh
chmod +x t.sh
./t.sh z
bash s.sh q
echo $?
command -v s.sh || echo nf
nosuchcmd_x 2>/dev/null
echo $?
