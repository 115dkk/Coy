# Read a file whose directory and name have spaces and Korean letters.
. ../lib.sh || exit 1
mkdir -p '한글 폴더/a b' || exit 1
printf '안녕 내용' > '한글 폴더/a b/파일 1.txt'
check glob "$(printf '%s' 한*/*/*)" '한글 폴더/a b/파일 1.txt'
cd '한글 폴더/a b' || exit 1
check contents "$(cat '파일 1.txt')" '안녕 내용'
ok
