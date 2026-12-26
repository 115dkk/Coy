// A hook for PreToolUse: refuses to write to a .env file.
import { readFileSync } from 'node:fs';

const call: { tool_input?: { file_path?: string } } = JSON.parse(readFileSync(0, 'utf8'));
const path: string = call.tool_input?.file_path ?? '';
if (path.split(/[/\\]/).at(-1) === '.env') {
  console.error('Secrets stand in .env. Ask the person to change it.');
  process.exit(2);
}
