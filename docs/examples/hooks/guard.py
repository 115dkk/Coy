"""A hook for PreToolUse: refuses to write to a .env file."""

import json
import re
import sys

call = json.load(sys.stdin)
path = call.get("tool_input", {}).get("file_path", "")
if re.split(r"[/\\]", path)[-1] == ".env":
    print("Secrets stand in .env. Ask the person to change it.", file=sys.stderr)
    sys.exit(2)
