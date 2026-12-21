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

export const programFile = (name, platform) => (platform === 'win32' ? `${name}.exe` : name);

/** The release asset that holds the runtime of platform `key`. */
export const runtimeAssetName = (key) => `mixdog-runtime-${platformOf(key).key}.tar.gz`;
