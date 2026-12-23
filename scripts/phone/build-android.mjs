#!/usr/bin/env node
// Builds the phone's core for Android and the Kotlin that calls it (native/phone, `coy-phone`), as the app's Gradle build and CI
// take them:
//   <out>/jniLibs/<abi>/libcoy_phone.so   what is packed into the app, without symbols
//   <out>/kotlin/dev/dkk115/coy/core/coy_phone.kt
// The Kotlin is made from the library that is packed, so the two always fit: UniFFI compares them when the app loads them.
// Usage: node scripts/phone/build-android.mjs [--abi arm64-v8a|x86_64]... [--out <folder>] [--dev]
//   Without --abi both are built. --out is native/phone/target/android when it is not named. --dev builds without optimisation.
// Needs `rustup target add aarch64-linux-android x86_64-linux-android` and the NDK below under ANDROID_HOME, or named by
// ANDROID_NDK_HOME. MIXDOG_CARGO, when set, is the command run in place of cargo, as in scripts/rust-crates-notice.mjs.
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, statSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

/** The long-term release of 2026 (r30). A runner of GitHub's has it. */
export const NDK = '30.0.16248370';
/** Android 12: the oldest that the app runs on. */
export const API = 31;
export const ABIS = { 'arm64-v8a': 'aarch64-linux-android', x86_64: 'x86_64-linux-android' };
/** A device may have pages of this size, and does not load a library whose parts are laid out for smaller ones. */
const PAGE = 0x4000;

const PHONE = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..', 'native', 'phone');

/** The folder of the pinned NDK's tools, or an error that says how to get it. */
export function ndkTools(env = process.env) {
  const sdk = env.ANDROID_HOME || env.ANDROID_SDK_ROOT;
  const ndk = env.ANDROID_NDK_HOME || (sdk && join(sdk, 'ndk', NDK));
  const properties = ndk && join(ndk, 'source.properties');
  if (!properties || !existsSync(properties))
    throw new Error(
      `no Android NDK ${NDK}: install it with sdkmanager "ndk;${NDK}" and set ANDROID_HOME, or set ANDROID_NDK_HOME`
    );
  const revision = /^Pkg\.Revision\s*=\s*(\S+)/m.exec(readFileSync(properties, 'utf8'))?.[1];
  if (revision !== NDK) throw new Error(`${ndk} is NDK ${revision}, and this build is made with ${NDK}`);
  const host = { linux: 'linux-x86_64', darwin: 'darwin-x86_64', win32: 'windows-x86_64' }[process.platform];
  return join(ndk, 'toolchains', 'llvm', 'prebuilt', host, 'bin');
}

/** What cargo and the C parts of the crates need to build for `target`. */
export function toolchainEnv(tools, target) {
  const [script, program] = process.platform === 'win32' ? ['.cmd', '.exe'] : ['', ''];
  const clang = join(tools, `${target}${API}-clang${script}`);
  const name = target.replaceAll('-', '_');
  return {
    [`CC_${name}`]: clang,
    [`AR_${name}`]: join(tools, `llvm-ar${program}`),
    [`CARGO_TARGET_${name.toUpperCase()}_LINKER`]: clang,
  };
}

/** The smallest alignment of the parts that are loaded, from what `llvm-readelf --program-headers --wide` prints. */
export function loadAlignment(headers) {
  const aligned = [...headers.matchAll(/^\s*LOAD\s.*\s0x([0-9a-f]+)\s*$/gm)].map(([, align]) =>
    Number.parseInt(align, 16)
  );
  if (!aligned.length) throw new Error(`no LOAD in the program headers:\n${headers}`);
  return Math.min(...aligned);
}

function run(command, args, env = {}, stdio = 'inherit') {
  const shell = process.platform === 'win32' && command.endsWith('.cmd');
  const { status, error, stdout } = spawnSync(command, args, {
    cwd: PHONE,
    env: { ...process.env, ...env },
    stdio,
    shell,
    encoding: 'utf8',
  });
  if (error) throw error;
  if (status !== 0) throw new Error(`${command} ${args.join(' ')} ended with ${status}`);
  return stdout;
}

export function build({ abis = Object.keys(ABIS), out = join(PHONE, 'target', 'android'), dev = false } = {}) {
  const tools = ndkTools();
  const program = process.platform === 'win32' ? '.exe' : '';
  const cargo = process.env.MIXDOG_CARGO || 'cargo';
  const profile = dev ? [] : ['--release'];
  const target = process.env.CARGO_TARGET_DIR ? resolve(PHONE, process.env.CARGO_TARGET_DIR) : join(PHONE, 'target');
  const built = abis.map((abi) => {
    const triple = ABIS[abi];
    if (!triple) throw new Error(`no such ABI: ${abi} (${Object.keys(ABIS).join(', ')})`);
    run(
      cargo,
      ['build', '--locked', ...profile, '-p', 'coy-phone', '--lib', '--target', triple],
      toolchainEnv(tools, triple)
    );
    const library = join(target, triple, dev ? 'debug' : 'release', 'libcoy_phone.so');
    const headers = run(join(tools, `llvm-readelf${program}`), ['--program-headers', '--wide', library], {}, [
      'ignore',
      'pipe',
      'inherit',
    ]);
    if (loadAlignment(headers) < PAGE) throw new Error(`${library} is laid out for pages smaller than 16 KiB`);
    const packed = join(out, 'jniLibs', abi, 'libcoy_phone.so');
    mkdirSync(dirname(packed), { recursive: true });
    run(join(tools, `llvm-strip${program}`), ['--strip-unneeded', '-o', packed, library]);
    return { abi, library, packed, bytes: statSync(packed).size };
  });
  const kotlin = join(out, 'kotlin');
  // The generator reads the interface from the symbols, which only the library before the strip has.
  const generator = ['run', '--locked', '-p', 'coy-phone', '--features', 'bindgen', '--bin', 'uniffi-bindgen', '--'];
  run(cargo, [...generator, 'generate', '--language', 'kotlin', '--no-format', '--out-dir', kotlin, built[0].library]);
  return { built, kotlin };
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const { values } = parseArgs({
    options: { abi: { type: 'string', multiple: true }, out: { type: 'string' }, dev: { type: 'boolean' } },
  });
  const { built, kotlin } = build({ abis: values.abi, out: values.out && resolve(values.out), dev: values.dev });
  for (const { abi, packed, bytes } of built) console.log(`${abi}: ${packed} (${bytes} bytes)`);
  console.log(`kotlin: ${kotlin}`);
}
