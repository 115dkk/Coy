#!/usr/bin/env node
// Print name=value lines for ci.yml. Test and lint the selected crates on Linux and Windows.
// Usage: node scripts/ci/core-select.mjs --changed <paths> [--all] [--daemon]
//          [--metadata <cargo metadata json>] [--root <repository root>]
//   --daemon: build the Linux dev daemon also when no crate of the core is selected (the phone lab runs it).
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { readdirSync, readFileSync } from 'node:fs';
import { join, posix, relative, resolve, sep } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

import { canonical } from './coverage/ids.mjs';
import {
  buildScriptReads,
  codeMap,
  inputReaders,
  isCoreInput,
  reachesOf,
  REVIEWED,
  TEST_PROGRAMS,
} from './core-inputs.mjs';

// Linux builds one archive and partitions the tests. Windows builds and tests in a single job.
export const TESTS_PER_LEG = 3000;
const LINUX = { os: 'linux', runner: 'ubuntu-22.04' };
export const SYSTEMS = [LINUX, { os: 'windows', runner: 'windows-2022' }];
const MAX_LEGS = 6;

const HACK = 'mixdog-workspace-hack';
// The nextest profiles of the #[ignore]d tests that need a Postgres runtime (native/core/.config/nextest.toml), each with the one
// crate whose tests it selects.
const PG_PROFILES = [
  { name: 'services-pg', package: 'mixdog-services' },
  { name: 'pg', package: 'mixdog-app-server-daemon' },
];
const slash = (path) => path.split(sep).join('/');

// A change to any of these reaches every crate: the build's own inputs, and this gate (release.yml has scripts of its own there).
const WHOLE = [
  /^native\/core\/(Cargo\.(toml|lock)|clippy\.toml)$/,
  /^native\/rustfmt\.toml$/,
  /^native\/core\/(\.cargo|\.config|build-support)\//,
  /^rust-toolchain\.toml$/,
  /^\.github\/workflows\/ci\.yml$/,
  /^\.github\/actions\/install-nextest\/action\.yml$/,
  /^scripts\/ci\/(?!release-)/,
];

// What every program's build reads beyond the crates it compiles: the workspace manifest and lockfile, the cargo config, the
// patched vendor crates and the toolchain pin.
const WORKSPACE_INPUTS = /^(native\/core\/(Cargo\.(toml|lock)|\.cargo\/|vendor\/)|rust-toolchain\.toml$)/;

// Node and Python test files, outside the crates, are loaded by no Rust job (a crate's own files are classified by their crate).
const NODE_TEST = /(?:\.test|-test)\.(?:mjs|ts)$/;

// The libraries of four standalone native tools are built into the core by the crates of the same name (their sources are
// `path = "../../../mixdog-spawn/src/lib.rs"` and so on); their own tests are not compiled by the core.
const STANDALONE = /^native\/(mixdog-(?:spawn|patch|graph|secure-desktop))\/(?:src\/|Cargo\.(?:toml|lock)$|build\.rs$)/;

// Reader text classification only: a changed file propagates whatever its name; a reader in these files reaches its tests alone.
export const TEST_ONLY = /(^|\/)(tests|benches|examples)\/|_tests?\.rs$|\/tests\.rs$/;
// The folders of a crate (relative to it) that only its test, bench and example targets compile.
const TARGET_ONLY = /^(tests|benches|examples)\//;

const escapeRegExp = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

function walkRust(dir, out = []) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (entry.name === 'target' || entry.name === 'node_modules') continue;
    const path = join(dir, entry.name);
    if (entry.isDirectory()) walkRust(path, out);
    else if (entry.name.endsWith('.rs')) out.push(path);
  }
  return out;
}

export function readWorkspace({ root, metadata }) {
  const meta =
    metadata ??
    JSON.parse(
      execFileSync(
        'cargo',
        [
          'metadata',
          '--locked',
          '--no-deps',
          '--format-version',
          '1',
          '--manifest-path',
          join(root, 'native/core/Cargo.toml'),
        ],
        { cwd: join(root, 'native/core'), encoding: 'utf8', maxBuffer: 1 << 28 }
      )
    );
  const names = new Set(meta.packages.map((pkg) => pkg.name));
  return meta.packages.map((pkg) => ({
    name: pkg.name,
    dir: slash(relative(root, resolve(pkg.manifest_path, '..'))),
    deps: [...new Set(pkg.dependencies.map((dep) => dep.name).filter((name) => names.has(name)))],
    // What a build of the crate compiles: normal and build dependencies, optional ones included.
    buildDeps: [
      ...new Set(
        pkg.dependencies
          .filter((dep) => dep.kind !== 'dev')
          .map((dep) => dep.name)
          .filter((name) => names.has(name))
      ),
    ],
    requiredFeatures: [...new Set((pkg.targets ?? []).flatMap((target) => target['required-features'] ?? []))],
    // brand-keep-next-line: Cargo metadata is an internal identifier
    testFeatures: pkg.metadata?.mixdog?.['test-features'] ?? [],
  }));
}

const CFG_TEST = /#\[\s*cfg\s*\(\s*test\s*\)\s*\]/y;
const INNER_CFG_TEST = /#!\[\s*cfg\s*\(\s*test\s*\)\s*\]/y;
const ANY_CFG_TEST = /#!?\[\s*cfg\s*\(\s*test\s*\)\s*\]/;

/** A Rust source split into the items under a plain #[cfg(test)] (a file under #![cfg(test)] whole) and the rest. */
export function splitCfgTest(text) {
  if (!ANY_CFG_TEST.test(text)) return { product: text, tests: '' };
  const code = codeMap(text);
  const product = [];
  const tests = [];
  let depth = 0;
  let from = 0;
  // The item under #[cfg(test)]: where it starts and the bracket depth it ends at.
  let item = null;
  const close = (end) => {
    tests.push(text.slice(item.start, end));
    from = end;
    item = null;
  };
  for (let i = 0; i < text.length; ) {
    if (!code[i]) {
      i += 1;
      continue;
    }
    const c = text[i];
    if (c === '#' && item === null) {
      INNER_CFG_TEST.lastIndex = i;
      if (depth === 0 && INNER_CFG_TEST.test(text)) return { product: '', tests: text };
      CFG_TEST.lastIndex = i;
      if (CFG_TEST.test(text)) {
        product.push(text.slice(from, i));
        from = i;
        item = { start: i, depth };
        i = CFG_TEST.lastIndex;
        continue;
      }
    }
    if (c === '{' || c === '(' || c === '[') depth += 1;
    else if (c === '}' || c === ')' || c === ']') {
      depth -= 1;
      // A closing bracket below the item's depth ends the block around it; one back at its depth ends its own body.
      if (item && depth < item.depth) close(i);
      else if (item && depth === item.depth && c === '}') close(i + 1);
    } else if (item && depth === item.depth && (c === ';' || c === ',')) close(i + 1);
    i += 1;
  }
  product.push(text.slice(from));
  return { product: product.join(''), tests: tests.join('\n') };
}

// A path named in a comment is prose, not a read.
const withoutCommentLines = (text) => text.replace(/^[ \t]*\/\/.*$/gm, '');

// The text of each source under `root`, read once: the selection and the store keys go over the same files.
function sourceTexts(root) {
  const texts = new Map();
  return (path) => {
    if (!texts.has(path)) texts.set(path, readFileSync(join(root, path), 'utf8'));
    return texts.get(path);
  };
}

// Comments and string contents blanked, line breaks kept.
function codeOnly(text) {
  const code = codeMap(text);
  let out = '';
  for (let from = 0, to = 0; from < text.length; from = to) {
    while (to < text.length && code[to] === code[from]) to += 1;
    const run = text.slice(from, to);
    out += code[from] ? run : run.replace(/[^\n]/g, ' ');
  }
  return out;
}

// One read of each crate's sources, split into what its tests alone compile and the rest.
function crateTexts(root, sourceOf) {
  const texts = new Map();
  return (crate) => {
    if (!texts.has(crate.name)) {
      const product = [];
      const tests = [];
      const files = [];
      let count = 0;
      for (const file of walkRust(join(root, crate.dir))) {
        const text = sourceOf(slash(relative(root, file)));
        const inside = slash(relative(join(root, crate.dir), file));
        const split = TEST_ONLY.test(inside) ? { product: '', tests: text } : splitCfgTest(text);
        product.push(withoutCommentLines(split.product));
        tests.push(withoutCommentLines(split.tests));
        if (split.product) files.push({ path: slash(relative(root, file)), text: split.product });
        count += (text.match(/#\[\s*(?:[A-Za-z0-9_]+::)*(?:test|rstest|test_case)\b/g) ?? []).length;
      }
      texts.set(crate.name, { product: product.join('\n'), tests: tests.join('\n'), files, count });
    }
    return texts.get(crate.name);
  };
}

// A crate names a path when its sources spell a prefix of it two or more segments deep (`fixtures/agent`) or join its first
// two segments one after the other (`.join("fixtures").join("agent")`), or spell a crate's folder as a path segment.
function pathNames(path) {
  const parts = path.split('/');
  const forms = [parts];
  if (path.startsWith('native/core/')) forms.push(parts.slice(2));
  if (path.startsWith('native/core/crates/')) forms.push(parts.slice(3));
  const plain = new Set();
  const joined = [];
  for (const form of forms) {
    const minimum = form[0] === 'native' && form[1] === 'core' ? 4 : 2;
    for (let end = form.length; end >= minimum; end -= 1) plain.add(form.slice(0, end).join('/'));
    // A crate's own name counts only as a path segment (`mixdog-store/src`, `.join("mixdog-store")`): prose names crates freely.
    if (form.length === 1) joined.push(new RegExp(`${escapeRegExp(form[0])}["'/\\\\]`));
    if (form.length >= 2 && minimum === 2)
      joined.push(new RegExp(`"${escapeRegExp(form[0])}"[\\s\\S]{0,160}?"${escapeRegExp(form[1])}"`));
  }
  return { plain: [...plain], joined };
}

export function crateReaders(root, crates, sourceOf = sourceTexts(root)) {
  const textOf = crateTexts(root, sourceOf);
  const readerCache = new Map();
  const readers = (path) => {
    if (readerCache.has(path)) return readerCache.get(path);
    const { plain, joined } = pathNames(path);
    const hit = (text) => plain.some((key) => text.includes(key)) || joined.some((re) => re.test(text));
    const product = [];
    const testOnly = [];
    for (const crate of crates) {
      if (crate.name === HACK) continue;
      const text = textOf(crate);
      if (hit(text.product)) product.push(crate.name);
      else if (hit(text.tests)) testOnly.push(crate.name);
    }
    const result = { product, testOnly };
    readerCache.set(path, result);
    return result;
  };
  // What a crate's product sources include (#[path], include_str! and the like): a test-only file among them is compiled
  // into the crate's dependents too.
  const includeCache = new Map();
  const included = (crate, path) => {
    if (!includeCache.has(crate.name))
      includeCache.set(
        crate.name,
        textOf(crate).files.flatMap((file) =>
          reachesOf(file.path, file.text, crate.dir).flatMap((reach) => (reach.path === undefined ? [] : [reach.path]))
        )
      );
    return includeCache.get(crate.name).some((reach) => path === reach || path.startsWith(`${reach}/`));
  };
  // A module file under src/ that the crate's tests alone compile: a `mod` line on its chain of declarations up to the crate
  // root stands under a plain #[cfg(test)] (splitCfgTest). Anything else is not proved and counts as product: a declaration
  // under another attribute (`#[cfg(any(test, feature = ...))]`), one made through #[path], one in a binary root as well as
  // the library's, one not found (a deleted or renamed file).
  const declarations = new Map();
  const declarationsIn = (parent) => {
    if (!declarations.has(parent)) {
      let text = null;
      try {
        text = sourceOf(parent);
      } catch {}
      // A `mod` line in a comment or a string declares nothing.
      declarations.set(parent, text === null ? null : splitCfgTest(codeOnly(text)));
    }
    return declarations.get(parent);
  };
  const testModules = new Map();
  const testModule = (crate, path) => {
    const key = `${crate.dir}\0${path}`;
    if (!testModules.has(key)) testModules.set(key, isTestModule(crate, path));
    return testModules.get(key);
  };
  const isTestModule = (crate, file) => {
    const src = `${crate.dir}/src`;
    const roots = ['lib.rs', 'main.rs'];
    if (!file.startsWith(`${src}/`)) return false;
    const dir = posix.dirname(file);
    const base = posix.basename(file);
    if (dir === src && roots.includes(base)) return false;
    const moduleDir = base === 'mod.rs' ? dir : null;
    const name = moduleDir ? posix.basename(moduleDir) : base.replace(/\.rs$/, '');
    const parentDir = moduleDir ? posix.dirname(moduleDir) : dir;
    const parents =
      parentDir === src ? roots.map((rootFile) => `${src}/${rootFile}`) : [`${parentDir}.rs`, `${parentDir}/mod.rs`];
    const declares = new RegExp(`(?:^|[^\\w])mod\\s+${escapeRegExp(name)}\\s*;`);
    const product = [];
    let test = false;
    for (const parent of parents) {
      const split = declarationsIn(parent);
      if (split === null) continue;
      if (declares.test(split.product)) product.push(parent);
      else if (declares.test(split.tests)) test = true;
    }
    if (product.length === 0) return test;
    if (test || product.length > 1) return false;
    return testModule(crate, product[0]);
  };
  return { textOf, readers, included, testModule };
}

// Test-only files that a feature of the crate links into its product build (DEV_LINKED_TESTS).
const devLinked = (path) =>
  path === 'native/core/crates/mixdog-core-session/src/session/tests.rs' ||
  path.startsWith(DEV_LINKED_TESTS) ||
  path === 'native/core/crates/mixdog-core-session/src/session/worktree_tests.rs';

function classifyChanges({ changed, all, byName, owner, readers, included, testModule }) {
  let whole = all;
  const direct = new Set();
  const propagate = new Set();
  const reasons = [];
  for (const raw of changed) {
    const path = slash(raw.trim());
    if (!path) continue;
    if (whole) break;
    // Only the standalone jobs load this file; workspace jobs use native/core/.config/nextest.toml.
    if (path === 'native/.config/nextest-standalone.toml') continue;
    if (NODE_TEST.test(path) && !owner(path)) continue;
    if (WHOLE.some((re) => re.test(path))) {
      whole = true;
      reasons.push(`${path}: reaches every crate`);
      continue;
    }
    const standalone = STANDALONE.exec(path);
    if (standalone) {
      direct.add(standalone[1]);
      propagate.add(standalone[1]);
      continue;
    }
    const crate = owner(path);
    if (crate) {
      if (crate.name === HACK) {
        whole = true;
        reasons.push(`${path}: the workspace hack changes every crate's features`);
        continue;
      }
      direct.add(crate.name);
      // A file of the crate's tests/, benches/ or examples/ targets, or a module its tests alone compile (testModule), is
      // compiled by no dependent: the crate alone is tested again, unless its product sources include the file or a feature
      // links it (DEV_LINKED_TESTS). A test-like name proves nothing: such a module may be compiled into the product. It is no
      // ownership proof either: other crates use #[path] to compile those very modules (app-server-daemon reads app-server
      // tests), and the readers below find them by the path. A reader propagates when its product sources read it.
      const testFile =
        (TARGET_ONLY.test(path.slice(crate.dir.length + 1)) || testModule(crate, path)) &&
        !devLinked(path) &&
        !included(crate, path);
      if (!testFile) propagate.add(crate.name);
      // Readers of the file by its path, and of the crate's folder by name (a test that walks the crate's sources); a test
      // file's change reaches the folder's readers' own tests alone.
      for (const [found, carries] of [
        [readers(path), true],
        [readers(crate.dir), !testFile],
      ]) {
        for (const name of found.product) {
          direct.add(name);
          if (carries) propagate.add(name);
        }
        for (const name of found.testOnly) direct.add(name);
      }
      continue;
    }
    // Outside the crates: a core input whose readers are listed (INPUT_READERS, held complete by the wiring test) reaches them,
    // any other core input every crate; any other path is read by no core job (scripts/ci/core-inputs.mjs: the wiring test
    // fails on a core source that reads outside that set). The sources' mention of a path is no reader proof here: README.md is
    // named in comments and messages of crates that never read it.
    if (isCoreInput(path)) {
      const listed = inputReaders(path);
      if (listed && [...listed.product, ...listed.tests].every((name) => byName.has(name))) {
        for (const name of listed.product) {
          direct.add(name);
          propagate.add(name);
        }
        for (const name of listed.tests) direct.add(name);
        continue;
      }
      whole = true;
      reasons.push(`${path}: a core input outside the crates with no listed readers`);
    }
  }
  return { whole, direct, propagate, reasons };
}

function affectedPackages({ crates, byName, direct, propagate }) {
  // What compiles a changed or reading crate into its own build: reverse normal and build dependencies. A dev dependency
  // reaches only that crate's tests, so it is added once at the end and carries no further. Source readers are settled
  // by classifyChanges: a crate reached through a dependency has no changed file for another crate to read.
  const reached = new Set(propagate);
  for (let grew = true; grew; ) {
    grew = false;
    for (const crate of crates) {
      if (!reached.has(crate.name) && crate.buildDeps.some((dep) => reached.has(dep))) {
        reached.add(crate.name);
        grew = true;
      }
    }
  }
  const tested = crates.filter((crate) => crate.deps.some((dep) => reached.has(dep))).map((crate) => crate.name);
  const affected = new Set([...direct, ...reached, ...tested]);
  // Core media replays spawn this binary beside deps; include its package so
  // nextest archives the non-test executable and its CARGO_BIN_EXE metadata.
  if (affected.size && byName.has('mixdog-exthost-worker')) affected.add('mixdog-exthost-worker');
  // The packages whose programs a selected crate's tests start; one of them may have such tests too.
  const programs = Object.entries(TEST_PROGRAMS);
  for (const name of affected)
    for (const [file, needed] of programs)
      if (byName.has(name) && file.startsWith(`${byName.get(name).dir}/`))
        for (const needs of needed.packages) affected.add(needs);
  affected.delete(HACK);
  return [...affected].filter((name) => byName.has(name)).sort();
}

// The #[ignore]d tests that need a Postgres runtime run from the same build; a profile whose package is not in the build
// has nothing to run, and `--no-tests=fail` would fail it. Each profile gets its own Linux leg.
function pgProfilesOf(selected) {
  return PG_PROFILES.filter((profile) => selected.some((crate) => crate.name === profile.package)).map(
    (profile) => profile.name
  );
}

// The manifest folders of the packages whose rustdoc blocks a doctest leg runs (coverage/plan.json `rust.doctests`).
const DOCTEST_DIRS = JSON.parse(
  readFileSync(new URL('./coverage/plan.json', import.meta.url), 'utf8')
).rust.doctests.map((entry) => entry.manifestDir);

// The crate that owns a path: the one with the deepest directory containing it.
const ownerOf = (crates) => {
  const byDir = new Map();
  for (const crate of crates) if (!byDir.has(crate.dir)) byDir.set(crate.dir, crate);
  return (path) => {
    for (let end = path.length; end > 0; end = path.lastIndexOf('/', end - 1)) {
      const crate = byDir.get(path.slice(0, end));
      if (crate) return crate;
    }
    return undefined;
  };
};

// What mixdogd-linux gives `cargo build` for the three programs core-entry drives. The spec is hashed into their store key with
// their inputs: the same sources built with another profile, other features, flags or another compiler wrapper are other
// programs. `rustc-threads` is that action's RUSTC_WORKSPACE_WRAPPER. The wiring test holds the build step of ci.yml to it.
export const DEV_BUILD = {
  packages: ['mixdog-cli', 'mixdog-entry', 'mixdog-askpass'],
  bins: ['coyd', 'coy', 'coy-askpass'],
  profile: 'dev',
  features: ['dev-controls'],
  rustflags: '',
  target: 'host',
  wrapper: 'rustc-threads',
};

/**
 * The inputs of a program built from `packages`, as indexes into `paths`: every tracked file of the crates its build compiles, the
 * workspace manifest, lockfile, cargo config, vendor crates and toolchain pin (WORKSPACE_INPUTS), and the paths outside the crates
 * that its compiled sources and build scripts read (the folder of a module file read through #[path]). Not this gate, its scripts,
 * nor the rest of the core inputs. A crate is compiled when it is a normal or build dependency of one
 * compiled (optional ones included, whatever the features), or when a source the build compiles (any but a crate's tests/,
 * benches/ and examples/, and every file a compiled one includes) reaches into it (core-inputs.mjs reachesOf:
 * include_str!, include_bytes!, include!, #[path], the fixture macros, the CARGO_MANIFEST_DIR climbs; a reach to the repository
 * root counts what REVIEWED says it reads, and a reach the scan cannot resolve counts every crate).
 * The gate uses paths in index order; a local source scan can supply the working tree instead.
 */
export function storeInputs({
  root,
  crates,
  stage,
  paths = stagePaths(stage),
  packages,
  sourceOf = sourceTexts(root),
}) {
  const byName = new Map(crates.map((crate) => [crate.name, crate]));
  const owner = ownerOf(crates);
  const tracked = new Set(paths);
  // A program's build compiles no file of a crate's tests/, benches/ or examples/ unless a compiled source includes it.
  const sources = new Map();
  for (const path of paths) {
    const crate = path.endsWith('.rs') && !path.includes('/vendor/') && owner(path);
    if (crate && !TARGET_ONLY.test(path.slice(crate.dir.length + 1)))
      sources.set(crate.name, [...(sources.get(crate.name) ?? []), path]);
  }
  const built = new Set();
  const reads = new Set();
  const scanned = new Set();
  const pending = [...packages];
  const files = [];
  const add = (name) => {
    if (name && !built.has(name)) pending.push(name);
  };
  // A manifest's `path = "../..."` (a [lib] path, a path dependency) reaches beyond its crate.
  const manifests = new Set();
  const scanManifest = (dir) => {
    if (manifests.has(dir) || !tracked.has(`${dir}/Cargo.toml`)) return;
    manifests.add(dir);
    const manifest = readFileSync(join(root, dir, 'Cargo.toml'), 'utf8');
    for (const match of manifest.matchAll(/\bpath\s*=\s*"([^"]+)"/g)) read(posix.normalize(posix.join(dir, match[1])));
    // `name.workspace = true` takes the path the workspace manifest gives the dependency.
    for (const match of manifest.matchAll(
      /^([\w-]+)(?:\.workspace\s*=\s*true|\s*=\s*\{[^}\n]*\bworkspace\s*=\s*true)/gm
    ))
      if (workspacePaths.has(match[1])) read(posix.normalize(posix.join('native/core', workspacePaths.get(match[1]))));
  };
  const workspacePaths = new Map();
  if (tracked.has('native/core/Cargo.toml'))
    for (const match of readFileSync(join(root, 'native/core/Cargo.toml'), 'utf8').matchAll(
      /^([\w-]+)\s*=\s*\{[^}\n]*\bpath\s*=\s*"([^"]+)"/gm
    ))
      workspacePaths.set(match[1], match[2]);
  // A crate outside the workspace (the core's build of native/mixdog-spawn and the three like it, which `cargo metadata` of the
  // workspace does not list) and a standalone native tool are read whole: manifest, build script and every source, each scanned.
  const readTree = (dir) => {
    if (reads.has(dir)) return;
    reads.add(dir);
    for (const file of paths) if (file.startsWith(`${dir}/`) && file.endsWith('.rs')) files.push(file);
    scanManifest(dir);
  };
  function read(path) {
    const crate = owner(path);
    add(crate?.name);
    if (crate) return;
    const tree = /^native\/(?:mixdog-[^/]+|core\/crates\/[^/]+)/.exec(path)?.[0];
    // otherwise a module file brings its siblings: the folder of a Rust source is read
    if (tree) readTree(tree);
    else reads.add(path.endsWith('.rs') ? posix.dirname(path) : path);
  }
  while (pending.length || files.length) {
    if (pending.length) {
      const name = pending.pop();
      if (built.has(name)) continue;
      built.add(name);
      const crate = byName.get(name);
      if (!crate) continue;
      for (const dep of crate.buildDeps) add(dep);
      files.push(...(sources.get(name) ?? []));
      scanManifest(crate.dir);
      continue;
    }
    const file = files.pop();
    if (scanned.has(file)) continue;
    scanned.add(file);
    const base = owner(file)?.dir ?? file.slice(0, file.lastIndexOf('/'));
    const text = sourceOf(file);
    for (const reach of reachesOf(file, text, base)) {
      if (reach.path !== undefined) {
        read(reach.path);
        if (reach.path.endsWith('.rs') && tracked.has(reach.path)) files.push(reach.path);
      } else if (reach.review === 'root') for (const path of REVIEWED[file]?.reads ?? []) read(path);
      else for (const other of crates) add(other.name);
    }
    if (file.endsWith('/build.rs')) for (const path of buildScriptReads(text, base)) read(path);
  }
  // A path a compiled source reads that no crate owns: itself and what is under it, else (a file no one tracks, such as a
  // generated one a build script watches through its folder) the nearest folder that holds a tracked file.
  const roots = [...reads].map((read) => {
    let root = read;
    while (root && root !== '.' && !paths.some((path) => path === root || path.startsWith(`${root}/`)))
      root = posix.dirname(root);
    return root;
  });
  const inputs = [];
  paths.forEach((path, index) => {
    const crate = owner(path);
    if (
      crate
        ? built.has(crate.name)
        : WORKSPACE_INPUTS.test(path) || roots.some((root) => path === root || path.startsWith(`${root}/`))
    )
      inputs.push(index);
  });
  return { built, inputs };
}

// dev-controls links session::tests (with its submodules in session/tests/) and worktree_tests through test-support, so
// their contents stay in the dev key. For every other candidate, dev-store.mjs must prove absence from Cargo's dep-info before
// the job may save under the reduced key.
const DEV_LINKED_TESTS = 'native/core/crates/mixdog-core-session/src/session/tests/';
// The sources the dev keys leave out: a test-named file, or a module its crate's tests alone compile (testModule) on the
// conditions classifyChanges sets for one. A file no crate owns is not proved and stays in the key. dev-store.mjs refuses a
// build that compiled any of them.
export function devTestSources({ root, crates, metadata }) {
  const all = crates ?? readWorkspace({ root, metadata });
  return testSources({ owner: ownerOf(all), ...crateReaders(root, all) });
}

function testSources({ owner, included, testModule }) {
  return (path) => {
    if (!path.startsWith('native/core/crates/') || !path.endsWith('.rs') || devLinked(path)) return false;
    const crate = owner(path);
    if (!crate) return false;
    return TEST_ONLY.test(path) || (testModule(crate, path) && !included(crate, path));
  };
}

const stagePaths = (stage) => stage.map((entry) => entry.slice(entry.indexOf('\t') + 1));

function devStoreKey({ root, crates, stage, sourceOf, devTestSource }) {
  const paths = stagePaths(stage);
  const { inputs } = storeInputs({ root, crates, paths, packages: DEV_BUILD.packages, sourceOf });
  const hash = createHash('sha256').update(`${canonical(DEV_BUILD)}\n`);
  for (const index of inputs) {
    const entry = stage[index];
    // Keep file names and modes even for test sources that dev-store verifies are not compiled.
    hash.update(`${devTestSource(paths[index]) ? entry.replace(/^(100\d+) [a-f0-9]+ /, '$1 - ') : entry}\n`);
  }
  return hash.digest('hex').slice(0, 40);
}

export function selectCore({ root, changed, all = false, daemon = false, metadata, stage }) {
  const crates = readWorkspace({ root, metadata });
  const byName = new Map(crates.map((crate) => [crate.name, crate]));
  const owner = ownerOf(crates);

  const sourceOf = sourceTexts(root);
  const { textOf, readers, included, testModule } = crateReaders(root, crates, sourceOf);
  const { whole, direct, propagate, reasons } = classifyChanges({
    changed,
    all,
    byName,
    owner,
    readers,
    included,
    testModule,
  });

  let scope = 'none';
  let packages = [];
  if (whole) {
    scope = 'all';
    packages = crates.map((crate) => crate.name).sort();
  } else {
    packages = affectedPackages({ crates, byName, direct, propagate });
    if (packages.length) scope = 'packages';
  }

  const selected =
    scope === 'all' ? crates.filter((crate) => crate.name !== HACK) : packages.map((name) => byName.get(name));
  const tests = selected.reduce((sum, crate) => sum + textOf(crate).count, 0);

  const archiveArgs = scope === 'all' ? '--workspace' : packages.map((name) => `-p ${name}`).join(' ');
  const filter = scope === 'all' ? 'all()' : packages.map((name) => `package(=${name})`).join(' | ');
  // A partial build may not include the dependents that enable the crate's own test features in the full workspace.
  const features = selected
    .flatMap((crate) => {
      const enabled = new Set(crate.requiredFeatures);
      if (scope === 'packages') for (const feature of crate.testFeatures) enabled.add(feature);
      return [...enabled].map((feature) => `${crate.name}/${feature}`);
    })
    .join(',');
  const pgMatrix = pgProfilesOf(selected).map((profile) => ({ ...LINUX, profile }));
  const entry = selected.some((crate) => crate.name === 'mixdog-entry');
  const core = scope !== 'none';
  // Windows tests the same selection as Linux, on a pull request too (the owner, 2026-12-21).
  const systems = core ? SYSTEMS : [];
  const legs = core ? Math.min(MAX_LEGS, Math.max(1, Math.ceil(tests / TESTS_PER_LEG))) : 0;
  const partitions = Array.from({ length: legs }, (_, index) => ({ ...LINUX, part: index + 1, of: legs }));
  // The doctest packages (coverage/plan.json rust.doctests) the selection holds.
  const doctests = selected.filter((crate) => DOCTEST_DIRS.includes(crate.dir)).map((crate) => crate.name);
  return {
    core,
    core_systems: JSON.stringify(systems.map(({ os }) => os)),
    core_windows: core,
    build_matrix_linux: JSON.stringify({ include: core ? [LINUX] : [] }),
    lint_matrix: JSON.stringify({ include: core ? SYSTEMS : [] }),
    core_doctests: JSON.stringify(doctests),
    // Clippy lints the daemon, so it runs when the selection holds it.
    core_daemon: selected.some((crate) => crate.name === 'mixdog-app-server-daemon'),
    core_scope: scope,
    core_packages: scope === 'all' ? '' : packages.join(' '),
    core_archive_args: archiveArgs,
    core_filter: filter,
    core_features: features,
    core_pg: pgMatrix.length > 0,
    core_pg_matrix: JSON.stringify({ include: pgMatrix }),
    core_entry: entry,
    core_tests: tests,
    core_build: core,
    // The entry scenarios drive this coyd, and so does the phone lab, which asks for it (`daemon`) when no crate of the core changed.
    mixdogd_linux: entry || daemon,
    mixdogd_matrix_linux: JSON.stringify({ include: entry || daemon ? [{ ...LINUX, exe: '' }] : [] }),
    test_matrix_linux: JSON.stringify({ include: partitions }),
    ...(stage
      ? {
          store_key_mixdogd_dev: devStoreKey({
            root,
            crates,
            stage,
            sourceOf,
            devTestSource: testSources({ owner, included, testModule }),
          }),
        }
      : {}),
    reasons,
  };
}

function parseArgs(argv) {
  const out = { all: false, daemon: false };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--all') out.all = true;
    else if (arg === '--daemon') out.daemon = true;
    else if (arg === '--changed') out.changed = argv[++i];
    else if (arg === '--metadata') out.metadata = argv[++i];
    else if (arg === '--root') out.root = argv[++i];
    else throw new Error(`unknown argument ${arg}`);
  }
  return out;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const args = parseArgs(process.argv.slice(2));
  const root = resolve(args.root ?? fileURLToPath(new URL('../..', import.meta.url)));
  const changed = args.changed ? readFileSync(args.changed, 'utf8').split(/\r?\n/).filter(Boolean) : [];
  const result = selectCore({
    root,
    changed,
    all: args.all,
    daemon: args.daemon,
    metadata: args.metadata ? JSON.parse(readFileSync(args.metadata, 'utf8')) : undefined,
    stage: execFileSync('git', ['ls-files', '-s', '-z'], { cwd: root, encoding: 'utf8', maxBuffer: 1 << 28 })
      .split('\0')
      .filter(Boolean),
  });
  const { reasons, ...outputs } = result;
  for (const reason of reasons) console.error(`[core-select] ${reason}`);
  const scope = result.core_scope === 'all' ? '(every crate)' : result.core_packages;
  const legs = JSON.parse(result.test_matrix_linux).include.length;
  console.error(`[core-select] scope ${result.core_scope}: ${scope}; ${result.core_tests} tests, legs linux ${legs}`);
  for (const [name, value] of Object.entries(outputs)) console.log(`${name}=${value}`);
}
