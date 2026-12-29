# Files by name, depth, size and age, with something done to each.
mkdir -p a/b/c .git/objects target
touch a/one.txt a/b/two.txt a/b/c/three.md .git/objects/x target/out.txt
printf '%2000s' x > a/b/big.txt
find . -name '*.txt' -not -path './target/*' | sort
find . -maxdepth 2 -type d -not -path '*/.git*' | sort
find a -type f -size +1k
find a -name '*.txt' -exec basename {} \; | sort
find a \( -name '*.md' -o -name 'one*' \) -print | sort
find . -path ./.git -prune -o -type f -print | sort | head -3
find a -type f -name '*.txt' -print0 | sort -z | xargs -0 -n1 echo file:
find a -empty -type f | wc -l | tr -d ' '
find a -name 'one.txt' -delete; ls a
shopt -s globstar nullglob; for f in a/**/*.{txt,md}; do echo "$f"; done
