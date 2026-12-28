# Turn a hook request into a JSON denial and status 2.
set -euo pipefail
INPUT=$(cat <<'J'
{"tool_name":"Bash","tool_input":{"command":"cd x && rm -rf /tmp/zz"},"cwd":"C:\\a b"}
J
)
TOOL=$(echo "$INPUT" | jq -b -r '.tool_name // empty')
CMD=$(jq -b -r '.tool_input.command' <<< "$INPUT")
CWD=$(printf '%s' "$INPUT" | jq -b -r .cwd)
[[ "$TOOL" == "Bash" ]] || exit 0
if echo "$CMD" | grep -qE 'rm[[:space:]]+-rf[[:space:]]+/'
then
  jq -b -n --arg r "blocked in $CWD" '{hookSpecificOutput:{permissionDecision:"deny",permissionDecisionReason:$r}}'
  echo "Blocked: $CMD" >&2
  exit 2
fi
