# /tmp is the person's temporary folder, for the shell and for the programs it starts.
. ../lib.sh || exit 1
file=coy-tmp-$$
printf 'x' > "/tmp/$file"
check tool "$(cat "/tmp/$file")" x
check native "$(node -e 'process.stdout.write(String(fs.existsSync(process.argv[1])))' "/tmp/$file")" true
check folder "$(node -e 'process.stdout.write(String(fs.existsSync(path.join(os.tmpdir(), process.argv[1]))))' "$file")" true
rm "/tmp/$file"
ok
