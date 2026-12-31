# jq opens files with Korean names, by each way that it has.
. ../lib.sh || exit 1
mkdir -p '한글 폴더' && echo '{"a":[1]}' > '한글 폴더/값.json' && echo .a > '한글 폴더/식.jq'
check operand "$(jq -c .a '한글 폴더/값.json')" '[1]'
check program "$(jq -c -f '한글 폴더/식.jq' '한글 폴더/값.json')" '[1]'
check slurped "$(jq -nc --slurpfile s '한글 폴더/값.json' '$s')" '[{"a":[1]}]'
check raw "$(jq -n --rawfile r '한글 폴더/식.jq' '$r')" '".a\n"'
check drive "$(jq -c .a "$PWD/한글 폴더/값.json")" '[1]'
check awk "$(awk '{ print "x" $0 }' "$PWD/한글 폴더/식.jq")" 'x.a'
ok
