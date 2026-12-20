#!/usr/bin/env node
import { readFile } from 'node:fs/promises';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), '..');

/** The version of the Rust workspace every `mixdogd` is built from. */
export async function workspaceVersion(manifestPath = join(repoRoot, 'native/core/Cargo.toml')) {
  const text = await readFile(manifestPath, 'utf8');
  const section = /\[workspace\.package\]([\s\S]*?)(?:\n\[|$)/.exec(text)?.[1] ?? '';
  const version = /^\s*version\s*=\s*"([^"]+)"/m.exec(section)?.[1];
  if (!version) throw new Error(`no [workspace.package] version in ${manifestPath}`);
  return version;
}

const packageVersion = async (file) => JSON.parse(await readFile(file, 'utf8')).version;

/** Returns the release version, or throws naming every place that differs from it. */
export async function checkReleaseVersion(root = repoRoot) {
  const release = await packageVersion(join(root, 'package.json'));
  const core = await workspaceVersion(join(root, 'native/core/Cargo.toml'));
  if (core !== release)
    throw new Error(`release version is ${release} (package.json), but native/core/Cargo.toml [workspace.package] is ${core}`);
  return release;
}

if (process.argv[1] && pathToFileURL(resolve(process.argv[1])).href === import.meta.url) {
  try {
    console.log(`[release-version] ${await checkReleaseVersion()}`);
  } catch (error) {
    console.error(`[release-version] ${error.message}`);
    process.exitCode = 1;
  }
}
