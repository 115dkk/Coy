// Module resolution for the kept reference sources (native/desktop/assets/theme/reference). They still import two
// modules from where they lived in Mixdog's renderer: '../skin-color' (renderer/skin-color.ts) and
// './schema/mixdog-theme/v1.json' (renderer/appearance/schema). Both are kept beside them under other paths; this hook
// points those two imports there and leaves every other import alone.
const REFERENCE = new URL('../../../../assets/theme/reference/', import.meta.url);
const MOVED = new Map([
  ['../skin-color', new URL('skin-color.ts', REFERENCE).href],
  ['./schema/mixdog-theme/v1.json', new URL('../schema/mixdog-theme/v1.json', REFERENCE).href],
]);

export async function resolve(specifier, context, nextResolve) {
  const moved = context.parentURL?.startsWith(REFERENCE.href) ? MOVED.get(specifier) : undefined;
  return nextResolve(moved ?? specifier, context);
}
