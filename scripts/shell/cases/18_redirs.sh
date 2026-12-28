# Duplicate, redirect and close file descriptors.
{ echo out; echo err >&2; } 2>&1 | sort
{ echo o; echo e >&2; } 2>/dev/null
ls missing > f.txt 2>&1
wc -l < f.txt
echo a &> g.txt
echo b >> g.txt
cat g.txt
echo c |& cat
exec 3> h.txt
echo three >&3
exec 3>&-
cat h.txt
echo 1>&2 toerr
