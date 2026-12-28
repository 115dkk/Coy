# Pass an API route to a native program without turning it into a path.
. ../lib.sh || exit 1
actual=$(node.exe ../argv.cjs /api/v1)
check route "$actual" '["/api/v1"]'
ok
