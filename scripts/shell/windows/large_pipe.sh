# Send five MiB of binary data through a pipeline without corruption.
. ../lib.sh || exit 1
node.exe -e 'process.stdout.write(Buffer.alloc(5242880, 26))' | cat | node.exe -e '
let size = 0;
process.stdin.on("data", chunk => {
  if (!chunk.equals(Buffer.alloc(chunk.length, 26))) process.exit(1);
  size += chunk.length;
}).on("end", () => console.log(size));' > size
check status "$?" 0
check bytes "$(cat size)" 5242880
ok
