//! A phone can write the config registry. Its own access switch must never be part of it.
use mixdog_rt::{DurabilityIo, LaneToken as _};
use mixdog_statefile::{Opts, Peek};
use serde::{Deserialize, Serialize};
use std::path::Path;
use tokio_util::sync::CancellationToken;

/// The port unless the person chose another. The UAC Remote Controller, which the same person may run, has 7443.
pub const DEFAULT_PORT: u16 = 22690;

/// The lowest port that a program without special rights can take on every system.
pub const LOWEST_PORT: u16 = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub enabled: bool,
    pub port: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Self { enabled: false, port: DEFAULT_PORT }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u32,
    enabled: bool,
    port: u16,
}

impl Settings {
    pub async fn load(data: &Path, io: DurabilityIo) -> Result<Self, String> {
        let path = data.join("reach/settings.json");
        let job =
            io.submit_wait(&CancellationToken::new(), move |lane| mixdog_statefile::peek(lane, &path, None)).await.map_err(|_| "settings lane unavailable")?;
        match job.await.map_err(|_| "settings read stopped")?.map_err(|e| e.to_string())? {
            Peek::Absent => Ok(Self::default()),
            Peek::Value(value) => match serde_json::from_value(value) {
                Ok(Document { version: 1, enabled, port }) if port >= LOWEST_PORT => Ok(Self { enabled, port }),
                _ => Err("invalid or unsupported phone settings".into()),
            },
            Peek::Damaged(_) | Peek::Unsupported => Err("unreadable phone settings".into()),
        }
    }

    pub async fn store(self, data: &Path, io: DurabilityIo) -> Result<(), String> {
        let folder = data.join("reach");
        let job = io
            .submit_wait(&CancellationToken::new(), move |lane| -> std::io::Result<()> {
                mixdog_statefile::create_private_dir_all(lane, &folder)?;
                let value = serde_json::to_value(Document { version: 1, enabled: self.enabled, port: self.port })?;
                let opts = Opts { secret: true, fsync_dir: true, restore_backup: false, ..Opts::default() };
                mixdog_statefile::write_json(lane, &folder.join("settings.json"), &value, &opts).map(drop).map_err(std::io::Error::other)
            })
            .await
            .map_err(|_| "settings lane unavailable")?;
        job.await.map_err(|_| "settings write stopped")?.map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    #[allow(clippy::disallowed_methods, reason = "inspect the settings file and simulate damage")]
    async fn only_a_whole_private_document_can_enable_access() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let io = mixdog_rt::testing::tokens().durability_io;
        assert_eq!(Settings::load(data, io).await.unwrap(), Settings::default());
        let settings = Settings { enabled: true, port: 4555 };
        settings.store(data, io).await.unwrap();
        assert_eq!(Settings::load(data, io).await.unwrap(), settings);
        let path = data.join("reach/settings.json");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        for text in [r#"{"enabled":true}"#, r#"{"version":2,"enabled":true,"port":4555}"#, r#"{"version":1,"enabled":true,"port":1}"#, "{"] {
            std::fs::write(&path, text).unwrap();
            assert!(Settings::load(data, io).await.is_err());
        }
    }
}
