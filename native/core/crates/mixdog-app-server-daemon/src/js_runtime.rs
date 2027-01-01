//! An install with a JavaScript runtime describes it in `js-runtime.json` beside the `coyd` binary it ships with:
//!
//! ```json
//! { "program": "../../Mixdog.exe", "packageRoot": "../runtime.asar/node_modules/mixdog", "electron": true,
//!   "ortLibrary": "../runtime.asar.unpacked/node_modules/onnxruntime-node/bin/napi-v6/win32/x64/onnxruntime.dll" }
//! ```
//!
//! Relative paths are taken from the manifest's directory; a `program` without a path separator is searched on `PATH`.
//! A manifest without `ortLibrary` describes an install with no ONNX Runtime. Without a manifest neither runtime is present.

use std::ffi::OsStr;
use std::path::Path;
use std::path::PathBuf;

use mixdog_rt::LaneToken;
use serde::Deserialize;
use tokio_util::sync::CancellationToken;

use crate::compose::{Install, JsRuntime};

pub const MANIFEST_FILE: &str = "js-runtime.json";
const SKILL_ENTRY: &str = "src/skill-script-entry.mjs";

#[derive(Debug, thiserror::Error)]
pub enum JsRuntimeError {
    #[error("preparing the shipped tree: {0}")]
    Shipped(#[from] std::io::Error),
    #[error("the install has no JS runtime manifest {}", .manifest.display())]
    NotInstalled { manifest: PathBuf },
    #[error("reading {}: {source}", .path.display())]
    Read { path: PathBuf, source: std::io::Error },
    #[error("{} is not a JS runtime manifest: {source}", .path.display())]
    Parse { path: PathBuf, source: serde_json::Error },
    #[error("the JS interpreter {} named by {} does not exist", .program.display(), .manifest.display())]
    MissingProgram { program: PathBuf, manifest: PathBuf },
    #[error("the JS package root {} named by {} does not hold src/skill-script-entry.mjs", .root.display(), .manifest.display())]
    MissingPackage { root: PathBuf, manifest: PathBuf },
    #[error("the ONNX Runtime library {} named by {} does not exist", .library.display(), .manifest.display())]
    MissingOrtLibrary { library: PathBuf, manifest: PathBuf },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Manifest {
    program: String,
    package_root: String,
    #[serde(default)]
    electron: bool,
    #[serde(default)]
    ort_library: Option<String>,
    #[serde(default)]
    node_version: Option<String>,
}

/// The manifest beside `exe`, with its path and directory.
#[allow(clippy::disallowed_methods, reason = "runs in the callers' lane job, or before any runtime exists")]
fn read_manifest(exe: &Path) -> Result<(PathBuf, PathBuf, Manifest), JsRuntimeError> {
    let Some(dir) = exe.parent() else {
        return Err(JsRuntimeError::NotInstalled { manifest: PathBuf::from(MANIFEST_FILE) });
    };
    let manifest_path = dir.join(MANIFEST_FILE);
    let text = match std::fs::read_to_string(&manifest_path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(JsRuntimeError::NotInstalled { manifest: manifest_path });
        }
        Err(source) => return Err(JsRuntimeError::Read { path: manifest_path, source }),
    };
    let manifest: Manifest = serde_json::from_str(&text).map_err(|source| JsRuntimeError::Parse { path: manifest_path.clone(), source })?;
    Ok((dir.to_path_buf(), manifest_path, manifest))
}

/// One of the resolvers above as a job of `lane`, for a caller on the async runtime.
async fn on_lane<T: Send + 'static>(lane: impl LaneToken, resolver: fn() -> Result<T, JsRuntimeError>) -> Result<T, JsRuntimeError> {
    let lane_failed = |source| JsRuntimeError::Read { path: PathBuf::from("<lane job>"), source };
    let job = lane.submit(&CancellationToken::new(), move |_lane| resolver()).map_err(|_| lane_failed(std::io::Error::other("the lane is full")))?;
    job.await.map_err(|dropped| lane_failed(std::io::Error::other(dropped)))?
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "test setup copies the shipped files on the test thread")]
fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

pub fn resolve(exe: &Path, path: Option<&OsStr>) -> Result<JsRuntime, JsRuntimeError> {
    let (dir, manifest_path, manifest) = read_manifest(exe)?;
    runtime_from_manifest(exe, path, &dir, &manifest_path, manifest)
}

#[allow(clippy::disallowed_methods, reason = "runs inside the resolver's lane job or before the runtime starts")]
fn runtime_from_manifest(exe: &Path, path: Option<&OsStr>, dir: &Path, manifest_path: &Path, manifest: Manifest) -> Result<JsRuntime, JsRuntimeError> {
    let program = if manifest.program.contains(['/', '\\']) {
        dir.join(&manifest.program)
    } else {
        which(&manifest.program, path).unwrap_or_else(|| PathBuf::from(&manifest.program))
    };
    if !program.is_file() {
        return Err(JsRuntimeError::MissingProgram { program, manifest: manifest_path.to_owned() });
    }
    let package_root = dir.join(&manifest.package_root);
    if !package_present(&package_root) {
        return Err(JsRuntimeError::MissingPackage { root: package_root, manifest: manifest_path.to_owned() });
    }
    Ok(JsRuntime {
        program,
        package_root,
        electron: manifest.electron,
        core_program: exe.to_path_buf(),
        node_version: manifest.node_version,
        #[cfg(test)]
        ext_worker: None,
    })
}
pub fn resolve_ort_library(exe: &Path) -> Result<Option<PathBuf>, JsRuntimeError> {
    let (dir, manifest_path, manifest) = read_manifest(exe)?;
    ort_from_manifest(&dir, manifest_path, manifest.ort_library)
}

#[allow(clippy::disallowed_methods, reason = "runs inside the resolver's lane job or before the runtime starts")]
fn ort_from_manifest(dir: &Path, manifest_path: PathBuf, library: Option<String>) -> Result<Option<PathBuf>, JsRuntimeError> {
    let Some(library) = library else {
        return Ok(None);
    };
    let library = dir.join(library);
    if !library.is_file() {
        return Err(JsRuntimeError::MissingOrtLibrary { library, manifest: manifest_path });
    }
    Ok(Some(library))
}

fn resolve_install(exe: &Path, path: Option<&OsStr>) -> Result<(JsRuntime, Option<PathBuf>), JsRuntimeError> {
    let (dir, manifest_path, mut manifest) = read_manifest(exe)?;
    let library = manifest.ort_library.take();
    let js = runtime_from_manifest(exe, path, &dir, &manifest_path, manifest)?;
    Ok((js, ort_from_manifest(&dir, manifest_path, library)?))
}

/// Only absence is optional. Never hide an invalid manifest behind the embedded tree.
pub fn current_install() -> Result<(Install, Option<PathBuf>), JsRuntimeError> {
    let exe = current_exe()?;
    match resolve_install(&exe, std::env::var_os("PATH").as_deref()) {
        Ok((js, ort)) => Ok((js.into(), ort)),
        Err(JsRuntimeError::NotInstalled { .. }) => {
            let shipped_root = std::env::var_os("COY_ROOT").map(PathBuf::from).unwrap_or_default();
            Ok((Install { core_program: exe, js: None, shipped_root }, None))
        }
        Err(error) => Err(error),
    }
}

pub(crate) async fn resolve_install_on(lane: impl LaneToken) -> Result<(Install, Option<PathBuf>), JsRuntimeError> {
    on_lane(lane, current_install).await
}

impl Install {
    /// Called after the data lock and migration barrier for migrate/serve. Exec has no owner and cannot repair or retire.
    pub fn prepare(&mut self, data: &Path, owner: Option<&crate::ownership::CoreOwnership>) -> Result<(), JsRuntimeError> {
        self.prepare_on(&mixdog_fsio::Unlaned, data, owner)
    }

    fn prepare_on(&mut self, io: &impl mixdog_fsio::WriteProof, data: &Path, owner: Option<&crate::ownership::CoreOwnership>) -> Result<(), JsRuntimeError> {
        if self.shipped_root.as_os_str().is_empty() {
            self.shipped_root = crate::shipped::unpack(io, data, owner)?;
        }
        Ok(())
    }

    pub(crate) async fn prepare_serve(
        mut self,
        lane: mixdog_rt::MaintenanceIo,
        owner: std::sync::Arc<crate::ownership::CoreOwnership>,
    ) -> Result<Self, JsRuntimeError> {
        let job = lane
            .submit(&CancellationToken::new(), move |io| {
                self.prepare_on(io, owner.data_dir().path(), Some(&owner))?;
                crate::shipped::retire(io, &owner)?;
                Ok(self)
            })
            .map_err(|_| std::io::Error::other("the maintenance lane is full"))?;
        job.await.map_err(std::io::Error::other)?
    }
}

fn current_exe() -> Result<PathBuf, JsRuntimeError> {
    std::env::current_exe().map_err(|source| JsRuntimeError::Read { path: PathBuf::from("<current exe>"), source })
}
/// The runtime of the running binary's install, for a caller that has no runtime yet.
pub fn resolve_current() -> Result<JsRuntime, JsRuntimeError> {
    resolve(&current_exe()?, std::env::var_os("PATH").as_deref())
}
/// [`resolve_ort_library`] of the running binary's install.
pub fn resolve_ort_library_current() -> Result<Option<PathBuf>, JsRuntimeError> {
    resolve_ort_library(&current_exe()?)
}
/// [`resolve_current`] as a job of `lane`, for a caller on the async runtime.
pub async fn resolve_current_on(lane: impl LaneToken) -> Result<JsRuntime, JsRuntimeError> {
    on_lane(lane, resolve_current).await
}
/// [`resolve_ort_library_current`] as a job of `lane`, for a caller on the async runtime.
pub async fn resolve_ort_library_current_on(lane: impl LaneToken) -> Result<Option<PathBuf>, JsRuntimeError> {
    on_lane(lane, resolve_ort_library_current).await
}
/// A package root inside an `.asar` archive is readable only by Electron, so only the archive
/// file is checked; any other root must hold the skill entry.
#[allow(clippy::disallowed_methods, reason = "runs only inside `resolve`")]
fn package_present(root: &Path) -> bool {
    match root.ancestors().find(|p| p.extension().is_some_and(|e| e == "asar")) {
        Some(archive) => archive.is_file(),
        None => root.join(SKILL_ENTRY).is_file(),
    }
}
#[allow(clippy::disallowed_methods, reason = "runs only inside `resolve`")]
fn which(name: &str, path: Option<&OsStr>) -> Option<PathBuf> {
    let suffixes: &[&str] = if cfg!(windows) { &["", ".exe", ".cmd"] } else { &[""] };
    std::env::split_paths(path?).flat_map(|dir| suffixes.iter().map(move |suffix| dir.join(format!("{name}{suffix}")))).find(|candidate| candidate.is_file())
}
/// The folders this install runs programs from, and those of the runtimes and tools it brings into `data_dir`; not `data_dir`
/// itself, whose scratch folders and worktrees hold the user's own programs.
pub(crate) fn own_folders(install: &Install, data_dir: &Path) -> Vec<PathBuf> {
    const IN_DATA: [&str; 8] = ["acp-agents", "ffmpeg-runtime", "local-provider", "office", "plugins", "runtime", "tools", "voice-runtime"];
    let mut folders: Vec<_> = install.core_program.parent().into_iter().map(Path::to_path_buf).collect();
    if let Some(js) = &install.js {
        folders.push(js.package_root.clone());
        // A non-bundled interpreter may be the system's.
        if js.electron {
            let app = js.program.ancestors().find(|path| path.extension().is_some_and(|extension| extension == "app")).or_else(|| js.program.parent());
            folders.extend(app.map(Path::to_path_buf));
        }
    }
    folders.extend(IN_DATA.map(|folder| data_dir.join(folder)));
    folders
}
/// A test install under `root`: a manifest, an interpreter file and a package root holding the
/// skill entry and `package.json`, resolved through [`resolve`] as a product install is.
#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "test setup writes the install on the test thread")]
pub(crate) fn fixture(root: &Path) -> Install {
    let core = root.join("core");
    let package = root.join("js");
    std::fs::create_dir_all(&core).unwrap();
    std::fs::create_dir_all(package.join("src")).unwrap();
    std::fs::write(core.join("node"), "").unwrap();
    std::fs::write(package.join(SKILL_ENTRY), "").unwrap();
    // The tree's own manifest: the composition reads its ersion (package_version).
    std::fs::write(package.join("package.json"), include_str!("../../../../../package.json")).unwrap();
    // The shipped files the composition reads from <packageRoot>/src: prompt rules, output styles, agents, defaults, workflow packs, orchestration texts and the voice manifest.
    let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../src");
    for dir in ["rules", "output-styles", "agents", "defaults", "workflows", "orchestration", "runtime/channels/data"] {
        copy_dir(&shipped.join(dir), &package.join("src").join(dir));
    }
    std::fs::write(core.join(MANIFEST_FILE), r#"{"program":"./node","packageRoot":"../js"}"#).unwrap();
    resolve(&core.join("coyd"), None).unwrap().into()
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests write their install on the test thread")]
mod tests {
    use super::*;

    fn install(manifest: &str) -> (tempfile::TempDir, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let core = root.path().join("core");
        std::fs::create_dir_all(&core).unwrap();
        std::fs::write(core.join("coyd"), "").unwrap();
        std::fs::write(core.join(MANIFEST_FILE), manifest).unwrap();
        let exe = core.join("coyd");
        (root, exe)
    }

    #[test]
    fn desktop_layout_reaches_the_app_binary_and_the_archive() {
        let (root, exe) = install(r#"{"program":"../app/Coy","packageRoot":"../runtime.asar/node_modules/mixdog","electron":true}"#);
        std::fs::create_dir_all(root.path().join("app")).unwrap();
        std::fs::write(root.path().join("app/Coy"), "").unwrap();
        // Inside an archive only the archive file can be checked.
        assert!(matches!(resolve(&exe, None), Err(JsRuntimeError::MissingPackage { .. })));
        std::fs::write(root.path().join("runtime.asar"), "").unwrap();
        let (js, ort) = resolve_install(&exe, None).unwrap();
        assert_eq!(ort, None);
        assert!(js.electron);
        assert!(js.program.ends_with("app/Coy") || js.program.ends_with("app\\Coy"));
        assert!(js.package_root.ends_with("node_modules/mixdog") || js.package_root.ends_with("node_modules\\mixdog"));
    }

    #[test]
    fn own_folders_are_the_installs_and_not_the_systems_or_the_users() {
        let js = |program: &str, electron: bool| {
            Install::from(JsRuntime {
                program: PathBuf::from(program),
                package_root: PathBuf::from("/pkg"),
                electron,
                core_program: PathBuf::from("/install/core/coyd"),
                node_version: None,
                ext_worker: None,
            })
        };
        let own = |install: &Install, path: &str| own_folders(install, Path::new("/data")).iter().any(|folder| Path::new(path).starts_with(folder));
        let native = Install { core_program: PathBuf::from("/install/core/coyd"), shipped_root: PathBuf::new(), js: None };
        assert!(own(&native, "/install/core/coyd") && own(&native, "/data/local-provider/bin/server"));
        assert!(!own(&native, "/usr/bin/node") && !own(&native, "/data/scratch/s/app"));
        let bundle = js("/Applications/Coy.app/Contents/MacOS/Coy", true);
        assert!(own(&bundle, "/Applications/Coy.app/Contents/Frameworks/Helper") && !own(&bundle, "/Applications/Other.app/Contents/MacOS/Other"));
        assert!(own(&js("/opt/Coy/mixdog", true), "/opt/Coy/chrome"));
        let node = js("/usr/bin/node", false);
        assert!(!own(&node, "/usr/bin/node") && own(&node, "/install/core/coyd") && own(&node, "/pkg/bin/tool"));
        assert!(own(&node, "/data/runtime/pg/bin/postgres") && own(&node, "/data/tools/biome"));
        assert!(!own(&node, "/data/scratch/s/app") && !own(&node, "/data/worktrees-v1/w/app"));
    }
}
