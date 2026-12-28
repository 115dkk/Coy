# Keep exec redirections in force across commands.
exec 3>&1 > out.log 2>&1
echo logged
echo error >&2
exec > /dev/null
echo gone
exec sh -c 'cat out.log >&3; exit 9'
