# Replace the shell with another program and return its status.
echo before
exec sh -c 'echo replaced; exit 9'
echo never
