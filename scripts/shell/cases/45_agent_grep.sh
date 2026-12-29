# What an agent looks for in a project: by pattern, by kind of file, with lines around, counted, and nothing found.
mkdir -p src/deep "src/with space" node_modules/x
printf 'fn main() {\n    run();\n}\n// TODO: tidy\n' > src/main.rs
printf 'const a = 1; // TODO\nexport { a };\n' > src/deep/a.ts
printf 'TODO 한글 메모\n' > "src/with space/memo.md"
printf 'TODO in a package\n' > node_modules/x/index.js
grep -rn "TODO" . --include='*.rs' --include='*.ts' | sort
grep -rl "TODO" . --exclude-dir=node_modules | sort
grep -n -A1 -B1 "run" src/main.rs
grep -c "a" src/deep/a.ts
grep -rniE "todo:|EXPORT" src | sort
grep -oE "[a-z]+\(\)" src/main.rs
grep -q "nothing like it" src/main.rs || echo "none: $?"
grep -rn "한글" src
grep -vE '^\s*(//|$)' src/main.rs | wc -l | tr -d ' '
