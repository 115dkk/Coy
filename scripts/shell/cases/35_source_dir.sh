# Locate a sourced file relative to its own directory.
cat > lib.sh <<'EOF'
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
greet() { echo "hi $1 from ${DIR##*/}"; }
EOF
mkdir -p libd
mv lib.sh libd/
source ./libd/lib.sh
greet me
. libd/lib.sh
echo "${0##*/}"
[[ "${BASH_SOURCE[0]}" == "$0" ]] && echo main
