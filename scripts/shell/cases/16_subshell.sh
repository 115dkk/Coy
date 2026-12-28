# Isolate changes in subshells but not in a brace group.
x=1
mkdir sub
(x=2; cd sub; echo "in $x ${PWD##*/}")
[ -d sub ] && echo "out $x"
{ echo grp; x=3; }
echo "$x"
y=$(x=9; echo "$x")
echo "$x $y"
(exit 4)
echo $?
