//! The files owned by dictation. Never derive a path from a request, or follow a link
//! when measuring or removing a tree. Keep the person's other weights on a model change.

use std::io;
use std::path::Path;
use std::time::Duration;

use mixdog_rt::time::{Instant, sleep};
use serde_json::{Value, json};

use super::pipeline::VoicePipeline;
use super::runtime::{RuntimeManifest, has_data, resolve_voice_runtime};
use crate::lane::{io_on_lane, on_lane};

const RUNTIMES: [&str; 2] = ["voice-runtime", "ffmpeg-runtime"];
/// How long Windows may take to let go of the files of a server that has just ended, or that a scanner reads.
const LET_GO: Duration = Duration::from_secs(10);

#[allow(clippy::disallowed_methods, reason = "runs on the durability lane")]
fn bytes(root: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(root) else { return 0 };
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }
    std::fs::read_dir(root).into_iter().flatten().flatten().map(|entry| bytes(&entry.path())).sum()
}

#[allow(clippy::disallowed_methods, reason = "runs on the durability lane")]
fn models_directory(dir: &Path) -> io::Result<()> {
    for path in [dir.join("voice"), dir.join("voice/models")] {
        match std::fs::symlink_metadata(path) {
            Ok(meta) if !meta.is_dir() => return Err(io::Error::other("Unexpected voice model directory")),
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

fn inventory(dir: &Path, models: &[RuntimeManifest]) -> (Vec<Value>, u64) {
    let root = dir.join("voice/models");
    let weights = models_directory(dir).map_or(0, |()| bytes(&root));
    let total = weights + RUNTIMES.iter().map(|name| bytes(&dir.join(name))).sum::<u64>();
    let rows = models
        .iter()
        .map(|m| {
            json!({
                "modelId": m.model_key, "id": m.model_id, "bytes": m.model_size,
                "installed": has_data(&root.join(&m.model_filename)),
            })
        })
        .collect();
    (rows, total)
}

fn absent_ok(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

#[allow(clippy::disallowed_methods, reason = "runs on the durability lane")]
fn remove(dir: &Path, models: &[RuntimeManifest], target: &str) -> io::Result<()> {
    models_directory(dir)?;
    let root = dir.join("voice/models");
    let runtime = matches!(target, "all" | "runtime");
    if runtime {
        for name in RUNTIMES {
            absent_ok(std::fs::remove_dir_all(dir.join(name)))?;
        }
    }
    for model in models {
        let weight = |filename: &str| {
            if !matches!(Path::new(filename).components().collect::<Vec<_>>().as_slice(), [std::path::Component::Normal(_)]) {
                return Err(io::Error::other("Invalid voice weight name"));
            }
            absent_ok(std::fs::remove_file(root.join(filename)))
        };
        if target == "all" || model.model_key == target {
            weight(&model.model_filename)?;
        }
        if runtime && let Some(vad) = &model.vad {
            weight(&vad.filename)?;
        }
    }
    if target == "all"
        && let Ok(entries) = std::fs::read_dir(&root)
    {
        for entry in entries {
            let entry = entry?;
            if entry.file_name().to_string_lossy().starts_with(".staging-") && entry.file_type()?.is_file() {
                absent_ok(std::fs::remove_file(entry.path()))?;
            }
        }
    }
    Ok(())
}

impl VoicePipeline {
    pub(super) async fn inventory(&self) -> io::Result<(Vec<Value>, u64)> {
        let (dir, models) = (self.data_dir().to_owned(), self.models().cloned().collect::<Vec<_>>());
        on_lane(self.lane(), move || inventory(&dir, &models)).await
    }

    pub(super) async fn model_installed(&self, model: &str) -> Result<bool, String> {
        let manifest = self.models().find(|m| m.model_key == model).ok_or("Unknown voice model")?.clone();
        let dir = self.data_dir().to_owned();
        on_lane(self.lane(), move || resolve_voice_runtime(&dir, &manifest).installed).await.map_err(|e| e.to_string())
    }

    pub(super) async fn remove(&self, target: &str) -> Result<(), String> {
        let (dir, models) = (self.data_dir().to_owned(), self.models().cloned().collect::<Vec<_>>());
        once_let_go(|| {
            let (dir, models, target) = (dir.clone(), models.clone(), target.to_owned());
            io_on_lane(self.lane(), move || remove(&dir, &models, &target))
        })
        .await
        .map_err(|e| e.to_string())
    }
}

/// Does `work` again while the system refuses it because a program has the files, for [`LET_GO`] at most.
async fn once_let_go<F: Future<Output = io::Result<()>>>(mut work: impl FnMut() -> F) -> io::Result<()> {
    // Windows denies the access to a program's file that is in use, as it does where a right is missing.
    let held = |error: &io::Error| mixdog_fsio::is_held_open(error) || cfg!(windows) && error.raw_os_error() == Some(5);
    let until = Instant::now() + LET_GO;
    loop {
        match work().await {
            Err(error) if held(&error) && Instant::now() < until => sleep(Duration::from_millis(200)).await,
            done => return done,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_removal_waits_until_the_system_has_let_go_of_the_files() {
        let tries = Cell::new(0);
        let refused = |until: u32, kind: io::ErrorKind| {
            tries.set(0);
            let tries = &tries;
            move || async move {
                tries.set(tries.get() + 1);
                if tries.get() > until { Ok(()) } else { Err(io::Error::from(kind)) }
            }
        };
        once_let_go(refused(3, io::ErrorKind::ResourceBusy)).await.unwrap();
        assert_eq!(tries.get(), 4);
        assert_eq!(once_let_go(refused(u32::MAX, io::ErrorKind::ResourceBusy)).await.unwrap_err().kind(), io::ErrorKind::ResourceBusy);
        // What no waiting changes is told at once.
        once_let_go(refused(u32::MAX, io::ErrorKind::StorageFull)).await.unwrap_err();
        assert_eq!(tries.get(), 1);
    }
}
