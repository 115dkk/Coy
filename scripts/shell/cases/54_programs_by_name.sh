# What the shell has built in is there as a program as well, for the tools that start one.
printf x > file
find . -name file -exec test -s {} \; -exec echo filled {} \;
find . -name file -exec false \; -print
find . -name file -exec true \; -print
env false; echo $?
env test 1 = 1; echo $?
env [ 1 = 2 ]; echo $?
echo x | xargs false; echo $?
echo x | xargs sh -c 'exit 3'; echo $?
timeout 5 sh -c 'exit 4'; echo $?
sleep 30 & echo $! | xargs kill; wait $!; [ $? -ne 0 ] && echo ended
awk 'BEGIN { system("exit 5") }'; awk 'BEGIN { print system("exit 5") }'
awk 'BEGIN { "printf %s a/b | tr / _" | getline line; print line; print "b\na" | "sort" }'
awk 'BEGIN { "printf %s '"'"'a\\b \"q\"'"'"'" | getline line; print line }'
