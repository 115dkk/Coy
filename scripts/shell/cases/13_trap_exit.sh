# Clean up in an EXIT trap without losing the exit status.
set -euo pipefail
tmp=$(mktemp -d)
cleanup() {
  local rc=$?
  rm -rf "$tmp"
  echo "clean rc=$rc"
  exit "$rc"
}
trap cleanup EXIT INT TERM
echo work > "$tmp/f"
cat "$tmp/f"
exit 7
