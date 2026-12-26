//! The caller has checked the download and gives us an empty folder of our own. Return the folder to publish, not the wrapper around it.

use std::path::{Path, PathBuf};

#[cfg(any(target_os = "linux", windows))]
use mixdog_core_base::support::on_lane_wait;
use mixdog_rt::MaintenanceIo;

#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "linux")]
pub(super) async fn extract(archive: &Path, stage: &Path, lane: MaintenanceIo) -> Result<PathBuf, String> {
    let (archive, stage) = (archive.to_owned(), stage.to_owned());
    on_lane_wait(lane, &mixdog_rt::CancellationToken::new(), move |proof| linux::unpack(proof, &archive, &stage))
        .await
        .map_err(super::text)?
        .map_err(|error| format!("Could not unpack the Gecko engine: {error}"))
}

#[cfg(windows)]
pub(super) async fn extract(archive: &Path, stage: &Path, lane: MaintenanceIo) -> Result<PathBuf, String> {
    use std::ffi::OsString;
    use std::time::Duration;

    use mixdog_spawn::owned::{OwnedChild, OwnedCommand, Reaped};

    // Mozilla's full installer only extracts when this is the sole argument. OwnedChild starts it without a console and holds it in a job.
    let archive = std::path::absolute(archive).map_err(|error| error.to_string())?;
    let mut option = OsString::from("/ExtractDir=");
    option.push(std::path::absolute(stage).map_err(|error| error.to_string())?);
    let mut command = OwnedCommand::new(archive).arg(option).bare();
    for name in ["TEMP", "TMP"] {
        if let Some(value) = std::env::var_os(name) {
            command = command.env(name, value);
        }
    }
    let (child, pipes) = OwnedChild::spawn(&command).await.map_err(|error| format!("Could not start the Gecko extractor: {error}"))?;
    drop(pipes);
    match mixdog_rt::time::timeout(Duration::from_secs(120), child.reaped().wait()).await {
        Ok(Reaped::Exited(status)) if status.success() => {}
        Ok(Reaped::Exited(status)) => return Err(format!("The Gecko extractor failed ({status}).")),
        Ok(Reaped::Lost(why)) => return Err(why),
        Err(_) => {
            child.kill();
            let _ = child.reaped().wait().await;
            return Err("The Gecko extractor took more than two minutes.".to_owned());
        }
    }
    let stage = stage.to_owned();
    on_lane_wait(lane, &mixdog_rt::CancellationToken::new(), move |proof| windows_folder(proof, stage)).await.map_err(super::text)?
}

#[cfg(windows)]
fn windows_folder(proof: &impl mixdog_fsio::ReadProof, stage: PathBuf) -> Result<PathBuf, String> {
    let core = stage.join("core");
    for folder in [stage, core] {
        if mixdog_fsio::is_file(proof, folder.join("firefox.exe")) {
            return Ok(folder);
        }
    }
    Err("The Gecko extractor did not leave an engine program.".to_owned())
}

#[cfg(not(any(target_os = "linux", windows)))]
pub(super) async fn extract(_: &Path, _: &Path, _: MaintenanceIo) -> Result<PathBuf, String> {
    Err("The Gecko engine is not available on this system.".to_owned())
}

#[cfg(all(test, windows))]
#[tokio::test]
async fn the_checked_setup_extracts_the_engine_without_installing_it() {
    let Some(source) = std::env::var_os("COY_GECKO_SETUP") else { return };
    let release = super::release().expect("a pinned Windows release");
    let download = tempfile::tempdir().unwrap();
    let archive = download.path().join("setup.exe");
    let stage = tempfile::Builder::new().prefix("engine stage ").tempdir().unwrap();
    let lane = mixdog_rt::testing::tokens().cpu_bulk;
    assert_eq!(mixdog_fsio::copy(&mixdog_fsio::Unlaned, source, &archive).unwrap(), release.bytes);
    assert_eq!(mixdog_services::model_install::sha256_file(lane, &archive).await.unwrap(), release.sha256);
    let folder = extract(&archive, stage.path(), mixdog_rt::testing::tokens().maintenance_io).await.unwrap();
    assert!(mixdog_fsio::is_file(&mixdog_fsio::Unlaned, folder.join("firefox.exe")));
    assert!(mixdog_fsio::is_file(&mixdog_fsio::Unlaned, folder.join("xul.dll")));
}
