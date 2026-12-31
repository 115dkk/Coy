# Text in the encodings that a Korean computer has.
printf '한글 ABC\n' > utf8
iconv -f UTF-8 -t CP949 utf8 > cp949 && od -An -tx1 cp949 | tr -s ' '
iconv -f cp949 -t utf-8 cp949
iconv -f euc-kr cp949
iconv -t UTF-16LE utf8 | od -An -tx1 | tr -s ' '
iconv -f UTF-8 -t UTF-16LE utf8 | iconv -f UTF-16LE -t UTF-8
printf 'a\xffb' | iconv -f UTF-8 -t UTF-8 2>/dev/null; echo " $?"
printf '한a' | iconv -c -f UTF-8 -t ASCII; echo
