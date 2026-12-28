# Return the status of the first job to finish.
(sleep 0.1; exit 4) &
(sleep 1; exit 5) &
wait -n
echo "first $?"
wait
jobs
echo done
