# Steps that go on only when the one before went well, and what a failure leaves behind.
mkdir -p work && cd work && echo ok > a && cat a || echo never
false && echo never || echo "after a failure: $?"
(cd / && exit 3); echo "status $?"
out=$(ls missing 2>&1) || echo "failed with $? and ${#out}" | sed 's/and [1-9][0-9]*/and words/'
if [ -f a ] && [[ $(cat a) == ok ]]; then echo yes; fi
for f in a b; do [ -e "$f" ] || { echo "no $f"; continue; }; echo "has $f"; done
command -v definitely-not-there || echo "not there"
type -t cd grep | head -1
timeout 1 sleep 5; echo "timeout $?"
sleep 0.2 & wait $! && echo waited
set -o pipefail; false | true; echo "pipe $?"
export X=1; env | grep -c '^X=1$'
test "$(printf 'a\nb')" = $'a\nb' && echo same
mv a "c d" && cp "c d" e && rm -f "c d" missing && ls
ln -s e link 2>/dev/null; cat link 2>/dev/null || cat e
realpath e | sed 's#.*/work/#work/#'
