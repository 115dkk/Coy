# Distinguish an expired timeout from a successful command.
timeout 1 sleep 5
echo "rc $?"
timeout 5 bash -c 'echo fast'
echo "rc $?"
