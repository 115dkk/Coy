# Handle a signal sent to this shell.
trap 'echo got term; exit 42' TERM
echo a
kill -TERM $$
sleep 1
echo never
