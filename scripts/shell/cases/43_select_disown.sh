# Read a selection without a terminal.
sleep 0.1 &
disown
select option in a b; do
  echo "$option"
  break
done <<< 2 2>/dev/null
