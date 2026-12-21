---
status: accepted (2026-12-21)
---

# coyd carries the files it reads and starts without a JavaScript runtime

Mixdog shipped `coyd` inside its Electron app or its npm package, next to a JavaScript runtime and the package's `src/` folder. A survey of the pre-release archive (2026-12-21) found that Coy's `coyd` cannot start from it:

- `coyd serve` refuses to start without a `js-runtime.json` beside it (`mixdog-app-server-daemon/src/lib.rs`, "every install ships the manifest"), and the manifest must name an interpreter that exists and a package root that holds `src/skill-script-entry.mjs` (`js_runtime.rs`).
- At run time the core reads the rules, output styles, agents, built-in skills and plugin manifest, orchestration files, workflows and the voice manifest from that package root's `src/` (or `COY_ROOT`).
- The archive carries only `coyd`, `coy`, `coy-askpass` and the Office templates.

The JavaScript runtime itself serves two features only: a person's own skill scripts (`coyd skill-run` runs them under `node`) and PowerPoint authoring scripts, which also need the `pptxgenjs`, `jszip` and `@napi-rs/canvas` packages. The five shipped skill scripts already run as Rust ports. The same manifest names the ONNX Runtime library that memory embeddings load; without one the core already runs with no models.

## Decisions

1. **The files are part of the program.** `coyd` embeds, at build time, every file under `src/` that the core reads at run time, and nothing else. A test holds the embedded list to what the core reads, so a new reader cannot reach a file the program lacks.
2. **Unpacked once per build.** On start, when neither `COY_ROOT` nor a manifest names a package root, `coyd` writes the embedded tree to `<data folder>/shipped/<content hash>/src`, through a temporary folder renamed into place, and uses it as its root. A tree already there with the right hash is used as it is. Once `coyd` holds the data folder's lock, it removes the other folders under `shipped/`, since only one daemon serves a data folder. The readers do not change: they read a real folder, as before.
3. **The JavaScript runtime is optional.** Without `js-runtime.json`, `coyd` starts with no JavaScript runtime and no ONNX Runtime. A person's skill scripts and PowerPoint authoring then fail with a message that says they need the JavaScript runtime; everything else works. With a manifest, `coyd` behaves as today, which keeps development checkouts and the tests unchanged. A manifest that names a missing interpreter or package is still an error, since someone wrote it on purpose.
4. **The archive proves it.** The release job starts the packed `coyd` from a folder with no manifest, under a throwaway home, and checks that a client completes its first exchange with it and reads the shipped rules and skills.

## Considered options

- **Pack `src/` and a manifest that names `node` on the PATH:** rejected. Every person would need Node.js installed before the daemon even starts, for two features most never use.
- **Read the embedded files in memory through a virtual file system:** rejected for now. Every reader of the root would change, and so would every test that writes a root of its own.
- **Bundle Node.js and the three packages in the archive:** possible later for PowerPoint authoring; it adds about 40 MB per platform and a second licence notice.

## Consequences

- A pre-release `coyd` starts on its own on Linux and Windows.
- Memory embeddings and the features that run JavaScript are off in an archive install until a later decision bundles their runtimes; the release notes say so.
- The memory cluster's Postgres runtime is still upstream's release asset (ADR 0014, decision 6).
