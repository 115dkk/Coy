# Quote shell words with printf and write a formatted value to a variable.
printf '%q ' "a b" "it's" '$x' "" 'a*'
echo
printf '%s\n' "${x@Q}"
y="q'w"
echo "${y@Q}"
printf '%05d %x %.2f %-5s| %b\n' 42 255 3.14159 ab 'a\tb'
printf -v z '%03d' 7
echo $z
