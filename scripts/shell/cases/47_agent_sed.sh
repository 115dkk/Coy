# Lines out of a file, and edits in place that leave the rest as it is.
seq 1 200 | sed 's/^/line /' > long.txt
sed -n '95,97p' long.txt
sed -n '$p' long.txt
sed -n '/line 19[89]/p' long.txt
printf 'name = "old"\nversion = "1.0.0"\n# end\n' > conf.toml
sed -i 's/^version = ".*"$/version = "1.1.0"/; /^# end$/d' conf.toml
cat conf.toml
sed -i.bak -E 's/(name) = "([a-z]+)"/\1 = "\2-new"/' conf.toml && diff conf.toml.bak conf.toml
sed '2i\inserted' conf.toml
sed -e '1a\after' -e 's|"|'"'"'|g' conf.toml
sed -n '1,3{=;p}' long.txt
printf 'a\tb\n' | sed 's/\t/ -> /'
wc -c < conf.toml | tr -d ' '
