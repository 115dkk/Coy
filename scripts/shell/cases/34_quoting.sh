# Keep quoted text and count characters rather than UTF-8 bytes.
echo $'a\tb\u00e9\x41' "$(echo "nested \"q\" $(echo in)")" 'single '"'"' q'
echo "back\\slash \$x \`"
a='*'
echo "$a"
echo "한글 ${#a}"
k="한글파일"
echo "${#k} ${k:0:2}"
touch "$k .txt"
ls *.txt
