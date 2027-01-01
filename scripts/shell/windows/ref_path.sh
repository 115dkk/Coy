# A colon alone does not make a Windows search path. Ask a native program, not a shell builtin.
. ../lib.sh || exit 1
args() { node.exe ../argv.cjs "$@"; }
check refs "$(args origin/main:.github/x a/b:./c HEAD:src/x :.github/x)" \
  '["origin/main:.github/x","a/b:./c","HEAD:src/x",":.github/x"]'
check other "$(args user@host:/var/www -v ./data:/work PATH=a/b:./c /api:/v1 a/b::./c)" \
  '["user@host:/var/www","-v","./data:/work","PATH=a/b:./c","/api:/v1","a/b::./c"]'
check drives "$(args /c/x:/c/y /c/x/a.jar:lib/b.jar /c/x:/work)" \
  '["C:\\x;C:\\y","/c/x/a.jar:lib/b.jar","C:/x:/work"]'
check inherited "$(REF=origin/main:.github/x LIST=a/b:./c MIX=lib/a:/c/x node.exe -p \
  'JSON.stringify([process.env.REF,process.env.LIST,process.env.MIX])')" \
  '["origin/main:.github/x","a/b:./c","lib\\a;C:\\x"]'
node=$(command -v node.exe) || exit 1
check path "$(PATH=a/b:./c "$node" -p 'process.env.PATH')" 'a\b;c'
ok
