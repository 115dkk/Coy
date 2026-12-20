import { posix } from 'node:path';

import { parseToml } from './toml-lite.mjs';

function indexAutoTargets(tracked) {
  const byDir = new Map();
  const add = (dir, entry) => {
    let list = byDir.get(dir);
    if (!list) {
      list = [];
      byDir.set(dir, list);
    }
    list.push(entry);
  };
  for (const file of tracked) {
    if (!file.endsWith('.rs')) continue;
    const slash = file.lastIndexOf('/');
    if (slash < 0) continue;
    const parent = file.slice(0, slash);
    const base = file.slice(slash + 1);
    if (parent === 'tests' || parent.endsWith('/tests') || parent === 'src/bin' || parent.endsWith('/src/bin')) {
      add(parent, { name: base.slice(0, -3), root: file });
    } else if (base === 'main.rs') {
      const grandSlash = parent.lastIndexOf('/');
      if (grandSlash >= 0) {
        const grand = parent.slice(0, grandSlash);
        if (grand === 'tests' || grand.endsWith('/tests') || grand === 'src/bin' || grand.endsWith('/src/bin')) {
          add(grand, { name: parent.slice(grandSlash + 1), root: file });
        }
      }
    }
  }
  return byDir;
}

function autoTargets(byDir, rel, dirName, kind, declared) {
  const entries = byDir.get(rel(dirName));
  if (!entries) return [];
  const targets = [];
  for (const entry of entries) {
    if (!declared.has(entry.root)) targets.push({ kind, name: entry.name, root: entry.root });
  }
  return targets;
}

function packageTargets(toml, rel, set, byDir) {
  const name = toml.package.name;
  const targets = [];
  const lib = toml.lib ?? {};
  const libPath = rel(lib.path ?? 'src/lib.rs');
  if (set.has(libPath) && lib.test !== false) {
    targets.push({
      kind: 'lib',
      name: lib.name ?? name.replaceAll('-', '_'),
      root: libPath,
      doctest: lib.doctest !== false,
    });
  }
  const declared = new Set();
  for (const bin of toml.bin ?? []) {
    const root = rel(
      bin.path ?? (bin.name === name && set.has(rel('src/main.rs')) ? 'src/main.rs' : `src/bin/${bin.name}.rs`)
    );
    declared.add(root);
    if (bin.test !== false) targets.push({ kind: 'bin', name: bin.name, root });
  }
  if (toml.package.autobins !== false) {
    if (
      set.has(rel('src/main.rs')) &&
      !declared.has(rel('src/main.rs')) &&
      !(toml.bin ?? []).some((bin) => bin.name === name)
    )
      targets.push({ kind: 'bin', name, root: rel('src/main.rs') });
    targets.push(...autoTargets(byDir, rel, 'src/bin', 'bin', declared));
  }
  for (const test of toml.test ?? []) {
    const root = rel(test.path ?? `tests/${test.name}.rs`);
    declared.add(root);
    if (test.test !== false) targets.push({ kind: 'test', name: test.name, root });
  }
  if (toml.package.autotests !== false) targets.push(...autoTargets(byDir, rel, 'tests', 'test', declared));
  return targets;
}

/** Examples and benches are compiled by `cargo test` but their tests do not run (test = false) unless a manifest entry says so. */
function nonTestTargetErrors(toml, path) {
  return [...(toml.example ?? []), ...(toml.bench ?? [])]
    .filter((entry) => entry.test === true)
    .map((entry) => ({
      code: 'example-or-bench-tests',
      path,
      line: 0,
      message: `${entry.name} sets test = true: no adapter runs it`,
    }));
}

/**
 * Packages and their test targets from tracked manifests.
 * @param {string[]} tracked tracked paths
 * @param {(path: string) => string} read
 */
export function readPackages(tracked, read) {
  const set = new Set(tracked);
  const byDir = indexAutoTargets(tracked);
  const packages = [];
  const errors = [];
  for (const path of tracked.filter((file) => posix.basename(file) === 'Cargo.toml')) {
    let toml;
    try {
      toml = parseToml(read(path));
    } catch (error) {
      errors.push({ code: 'manifest-parse-error', path, line: 0, message: error.message });
      continue;
    }
    if (!toml.package) continue;
    const dir = posix.dirname(path) === '.' ? '' : posix.dirname(path);
    const rel = (file) => (dir ? posix.join(dir, file) : file);
    errors.push(...nonTestTargetErrors(toml, path));
    packages.push({
      name: toml.package.name,
      manifest: path,
      dir,
      targets: packageTargets(toml, rel, set, byDir),
      features: toml.features ?? {},
      toml,
    });
  }
  return { packages, errors };
}
