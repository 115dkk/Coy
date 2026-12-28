# Match case patterns and continue into another arm.
for c in "git push" "rm -rf /" foo.TXT 7; do
  case "$c" in
    git\ *) echo git;;
    rm*|del*) echo danger;;
    *.[tT][xX][tT]) echo txt;;
    [0-9]) echo num;;
    *) echo other;;
  esac
done
case ab in
  a*) echo 1;;&
  *b) echo 2;&
  zz) echo 3;;
esac
