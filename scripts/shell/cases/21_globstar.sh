# Expand recursive, empty, extended and hidden-file globs.
mkdir -p d/e/f "d/sp ace"
touch d/a.ts d/e/b.ts d/e/f/c.ts d/.hid.ts "d/sp ace/x y.ts"
shopt -s globstar nullglob
for f in d/**/*.ts
do
  echo "$f"
done
echo *.none
shopt -u nullglob
echo *.none
echo d/{a,b}.ts {1..5..2}
shopt -s extglob
echo d/!(a.ts)
shopt -s dotglob
echo d/*
