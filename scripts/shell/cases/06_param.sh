# Trim, replace, change case and follow an indirect expansion.
f=/a/b/file.tar.gz
echo "${f##*/} ${f%/*} ${f%%.*} ${f#*.} ${f//a/_} ${f/#\/a/X} ${f/%gz/Z}"
s=Hello
echo "${s,,} ${s^^} ${s^} ${s:1:3} ${s: -2} ${#s} ${u:-def} ${u:=set} $u ${s:+alt}"
v=s
echo "${!v}"
