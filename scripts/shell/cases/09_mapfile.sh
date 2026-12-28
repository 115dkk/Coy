# Read lines into an array without their newlines.
mapfile -t l < <(printf 'one\ntwo x\nthree\n')
echo "${#l[@]} ${l[1]}"
readarray -t k <<< $'p\nq'
echo "${k[*]}"
