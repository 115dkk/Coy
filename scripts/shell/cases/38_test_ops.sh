# Test Unix file modes and symbolic link identity.
touch f
mkdir d
[ -f f ] && [ ! -s f ] && [[ -d d && ! -e g ]] && echo files
[[ abc == a* && abc != b* ]] && echo glob
[ 3 -gt 2 -a 1 -le 1 ] && echo num
[[ a < b ]] && echo lt
[[ -z "" && -n x ]] && echo zn
test -x f || echo nox
ln -s f l
[[ -L l && l -ef f ]] && echo link
[ "$(stat -c %s f)" = 0 ] && echo stat
