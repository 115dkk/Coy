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

/** The GNOME Shell extension that tells Computer Use which windows a Wayland session has. The core looks for it in
 *  `gnome-extension/` beside `coyd` (mixdog-tools `desktop/computer_gnome_extension.rs` `bundled_dir`) and copies it to the
 *  person's own extensions, so the Linux layout carries it. */
export const GNOME_EXTENSION_DIR = 'gnome-extension/coy-windows@115dkk.github.io';
export const GNOME_EXTENSION_SOURCE = resolve(
  dirname(fileURLToPath(import.meta.url)),
  '../native',
  GNOME_EXTENSION_DIR
);
export const GNOME_EXTENSION_FILES = Object.freeze([
  'LICENSE',
  'extension.js',
  'indicator.js',
  'metadata.json',
  'screenshot.js',
]);
