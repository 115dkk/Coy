// The platforms built by the Coy release workflow.
export const PLATFORMS = Object.freeze([
  { key: 'win32-x64', platform: 'win32', arch: 'x64', target: 'x86_64-pc-windows-msvc' },
  { key: 'linux-x64', platform: 'linux', arch: 'x64', target: 'x86_64-unknown-linux-gnu' },
]);

export const platformOf = (key) => {
  const found = PLATFORMS.find((entry) => entry.key === key);
  if (!found) throw new Error(`no release platform ${key}; known: ${PLATFORMS.map((entry) => entry.key).join(', ')}`);
  return found;
};

/** The programs of a runtime, beside each other (the core looks for coy-askpass and the templates beside coyd). */
export const NATIVE_PROGRAMS = Object.freeze(['coy', 'coyd', 'coy-askpass']);

/**
 * The native helpers the core runs, each built from its own workspace under native/ and packed in `native-tools/` beside
 * the programs: with no JavaScript runtime the core's package root is coyd's folder, and the core looks for them in its
 * `native-tools/` (mixdog-core `run_host/native_tools.rs`). mixdog-graph serves the code graph and the structural rules
 * of tidy; mixdog-computer serves Computer Use.
 */
export const NATIVE_TOOLS = Object.freeze(['mixdog-graph', 'mixdog-computer']);
export const NATIVE_TOOLS_DIR = 'native-tools';

export const programFile = (name, platform) => (platform === 'win32' ? `${name}.exe` : name);

/** The release asset that holds the runtime of platform `key`. */
export const runtimeAssetName = (key) => `mixdog-runtime-${platformOf(key).key}.tar.gz`;
