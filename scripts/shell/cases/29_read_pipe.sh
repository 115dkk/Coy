# Keep a pipeline read in the parent only with lastpipe.
x=init
echo val | read x
echo "$x"
shopt -s lastpipe
echo val2 | read x
echo "$x"
echo "a:b:c" | { IFS=: read -r p q r; echo "$r$q$p"; }
