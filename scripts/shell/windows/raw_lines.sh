# A named CR or a binary option opts the whole command out of text conversion.
. ../lib.sh || exit 1
printf 'a\r\nb\n' > in
for cr in $'\r' '\r' '\x0d' '\o015' '\d013' '\cM'; do
  check "grep $cr" "$(grep -c "$cr" in)" 1
  check "grep [$cr]" "$(grep "[$cr]$" in; printf .)" $'a\r\n.'
  check "sed $cr" "$(sed "s/[$cr]$/!/" in)" $'a!\nb'
done
check multi "$(grep -e '^a$' -e '\r' in; printf .)" $'a\r\n.'
check escaped "$(printf '%s\r\n' '\r' | grep '^\\r$'; printf .)" $'\\r\n.'
printf '%s\n' 'nomatch' '\r' > patterns
check patterns "$(grep -f patterns in; printf .)" $'a\r\n.'
printf '%s\n' 's/$/!/' 's/\r!/CR/' > script
check script "$(sed -f script in)" $'aCR\nb!'
check replacement "$(sed 's/$/\r/' in; printf .)" $'a\r\r\nb\r\n.'
for flag in -U --binary; do check "$flag" "$(grep "$flag" a in; printf .)" $'a\r\n.'; done
for flag in -b --binary; do check "$flag" "$(sed "$flag" 's/$/!/' in)" $'a\r!\nb!'; done
printf 'a\r\nb\0' > records
check grep-z "$(grep -z a records | tr '\0' .)" $'a\r\nb.'
check sed-z "$(sed -z 's/$/!/' records | tr '\0' .)" $'a\r\nb!.'
sed -i 's/\r$//' in || exit 1
check remove "$(cat in; printf .)" $'a\nb\n.'
check add "$(sed 's/$/\r/' in; printf .)" $'a\r\nb\r\n.'
ok
