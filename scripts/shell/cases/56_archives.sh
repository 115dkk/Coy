# gzip, zip, unzip and tar, with names in Korean.
mkdir -p src/deep '한글 폴더' && echo one > src/a.txt && echo two > src/deep/b.txt && echo 셋 > '한글 폴더/파일.txt'
gzip -k src/a.txt && zcat src/a.txt.gz && gunzip -c src/a.txt.gz && gzip -t src/a.txt.gz && echo whole
printf 'piped\n' | gzip | gzip -dc
rm src/a.txt.gz && gzip src/a.txt && [ ! -e src/a.txt ] && gunzip src/a.txt.gz && cat src/a.txt
printf 'no gzip' > plain && gzip -dc plain; echo $?
zip -qr all.zip src '한글 폴더' && unzip -Z1 all.zip | sort
unzip -p all.zip src/deep/b.txt
unzip -q all.zip -d out && cat 'out/한글 폴더/파일.txt' out/src/a.txt
unzip -qo all.zip 'src/*' -d some && find some -type f | sort
unzip -tq all.zip
unzip -q none.zip 2>/dev/null; echo $?
tar czf all.tgz src && mkdir t && tar xzf all.tgz -C t && cat t/src/deep/b.txt
tar cf - src | tar tf - | grep -c b.txt
