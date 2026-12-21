import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import * as brand from './brand.mjs';

test('runtime identities match Rust Brand', () => {
  const rust = readFileSync(new URL('../../../native/core/crates/mixdog-brand/src/lib.rs', import.meta.url), 'utf8');
  for (const [key, value] of Object.entries(brand)) {
    if (typeof value === 'string') assert.ok(rust.includes(`pub const ${key}: &str = "${value}";`), key);
  }
  assert.ok(rust.includes(`assert_eq!(discovery_folder_name(42), "${brand.discoveryFolderName(42)}")`));
});
