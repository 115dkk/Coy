import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

/** The Office engine reads `assets/templates` beside the running executable (mixdog-office-design `Environment::process`),
 *  and `coyd ext-worker` is that executable, so the folder sits beside `coyd` in every layout. */
export const OFFICE_TEMPLATES_DIR = 'assets/templates';
export const OFFICE_TEMPLATES_SOURCE = resolve(
  dirname(fileURLToPath(import.meta.url)),
  '../native/core/crates/mixdog-office-design',
  OFFICE_TEMPLATES_DIR
);
export const OFFICE_TEMPLATE_FILES = Object.freeze([
  'mixdog-executive.pptx',
  'mixdog-executive.pptx.mixdog.json',
  'mixdog-executive.mixdog-edit.pptx',
]);
