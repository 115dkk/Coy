# Only in-place output inherits the input line ends. A final CR without LF belongs to the text.
. ../lib.sh || exit 1
printf 'a\r\nb\nc\rd\r\ne\r' > in
check stdout "$(sed 's/$/!/' in; printf .)" $'a!\nb!\nc\rd!\ne\r!.'
check list "$(sed -n 'l' in)" $'a$\nb$\nc\\rd$\ne\\r$'
sed -i -e 's/$/!/' -e 'w copy' in || exit 1
check inplace "$(cat in; printf .)" $'a!\r\nb!\nc\rd!\r\ne\r!.'
check write "$(cat copy; printf .)" $'a!\nb!\nc\rd!\ne\r!.'
printf 'r1\r\nr2\n' > extra
for end in $'\r\n' $'\n'; do
  printf '1%s2%s3%s4%s5%s6%s' "$end" "$end" "$end" "$end" "$end" "$end" > in
  sed -i -e '1a after' -e '2i before' -e '3c changed' -e '4G' -e '5s/$/\nnew/' -e '6r extra' in || exit 1
  check added "$(cat in; printf .)" \
    "1${end}after${end}before${end}2${end}changed${end}4${end}${end}5${end}new${end}6${end}r1${end}r2${end}."
done
printf 'a\r\nb\nc\r\n' > in
sed -i 'a more' in || exit 1
check alternating "$(cat in; printf .)" $'a\r\nmore\r\nb\nmore\nc\r\nmore\r\n.'
printf 'a\r\nb\nc\r\n' > in
sed -i 'N;s/b/B/' in || exit 1
check joined "$(cat in; printf .)" $'a\r\nB\nc\r\n.'
ok
