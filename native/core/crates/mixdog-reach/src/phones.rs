//! The associations: which phones this PC knows, in `<data>/reach/phones.json`.
//!
//! The file decides who gets in, so it is read whole or not at all. One that is damaged lets nobody in, is reported in the
//! state at every start, and stays where it is until a new pairing needs its name; then it is kept beside the new one. No
//! older copy ever takes its place: it could bring a removed phone back.

use std::io;
use std::path::Path;
use std::path::PathBuf;

use mixdog_reach_wire::KeyDigest;
use mixdog_reach_wire::PublicKey;
use mixdog_reach_wire::clean_name;
use mixdog_reach_wire::pairing::AssociationId;
use mixdog_rt::DurabilityIo;
use mixdog_rt::LaneToken as _;
use mixdog_statefile::Opts;
use mixdog_statefile::Peek;
use serde::Deserialize;
use serde::Serialize;
use tokio_util::sync::CancellationToken;

/// The version of the file. A field that an older core must not overlook needs a new one.
const VERSION: u32 = 1;

/// The most phones one PC knows: with two connections of each they still leave half of the core's to everybody else.
pub(crate) const MAX_PHONES: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Phone {
    pub(crate) id: AssociationId,
    pub(crate) key: PublicKey,
    pub(crate) name: String,
    /// Empty when the phone did not say.
    pub(crate) model: String,
    /// Milliseconds since 1970.
    pub(crate) paired_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) last_seen_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) last_came_at: Option<u64>,
}

impl Phone {
    pub(crate) fn has_key(&self, key: &KeyDigest) -> bool {
        self.key.digest() == *key
    }
}

#[derive(Serialize, Deserialize)]
struct Document {
    version: u32,
    #[serde(default, rename = "hostDigest", skip_serializing_if = "Option::is_none")]
    host: Option<KeyDigest>,
    phones: Vec<Phone>,
}

/// What the file allows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Standing {
    Good,
    /// It does not read. The next write keeps it aside.
    Damaged(String),
    /// A newer core wrote it, or the system does not give it out: it is not written over.
    Unusable(String),
}

#[derive(Clone)]
pub(crate) struct PhonesFile {
    path: PathBuf,
    io: DurabilityIo,
}

impl PhonesFile {
    pub(crate) fn new(data: &Path, io: DurabilityIo) -> Self {
        Self { path: data.join("reach").join("phones.json"), io }
    }

    /// The phones the file names, none unless it is good.
    pub(crate) async fn load(&self) -> (Vec<Phone>, Standing, Option<KeyDigest>) {
        let path = self.path.clone();
        let read = self.on_lane(move |lane| mixdog_statefile::peek(lane, &path, None)).await;
        match read.and_then(|read| read) {
            Ok(Peek::Absent) => (Vec::new(), Standing::Good, None),
            Ok(Peek::Value(value)) => match phones_of(value) {
                Ok((phones, host)) => (phones, Standing::Good, host),
                Err(standing) => (Vec::new(), standing, None),
            },
            Ok(Peek::Damaged(reason)) => (Vec::new(), Standing::Damaged(reason), None),
            Ok(Peek::Unsupported) => (Vec::new(), Standing::Unusable("a newer version of Coy wrote it".to_owned()), None),
            Err(error) => (Vec::new(), Standing::Unusable(error.to_string()), None),
        }
    }

    /// Writes `phones` in place of what the file holds. With `set_aside` the present file, which is damaged, is kept as
    /// `phones.json.corrupt-<ms>`.
    pub(crate) async fn store(&self, phones: Vec<Phone>, set_aside: bool, host: Option<KeyDigest>, removal: bool) -> io::Result<()> {
        let path = self.path.clone();
        let written = self.on_lane(move |lane| {
            let result = (|| {
                if let Some(folder) = path.parent() {
                    mixdog_statefile::create_private_dir_all(lane, folder)?;
                }
                if set_aside {
                    mixdog_statefile::rename_with_retry(lane, &path, &mixdog_statefile::quarantine_path(lane, &path))?;
                }
                let document = serde_json::to_value(Document { version: VERSION, phones, host })?;
                let private = Opts { secret: true, fsync_dir: true, restore_backup: false, ..Opts::default() };
                mixdog_statefile::write_json(lane, &path, &document, &private).map(drop).map_err(io::Error::other)
            })();
            if removal && result.is_err() {
                // The old list would authorize a removed phone on restart. Keep the original error
                // even when this succeeds: the remaining phones still need to be written.
                let _ = mixdog_statefile::rename_with_retry(lane, &path, &mixdog_statefile::quarantine_path(lane, &path));
            }
            result
        });
        written.await?
    }

    async fn on_lane<T: Send + 'static>(&self, job: impl FnOnce(&mixdog_rt::InLane<DurabilityIo>) -> T + Send + 'static) -> io::Result<T> {
        // Waits for its turn: a full lane at the core's start would otherwise be a list that cannot be read.
        let job = self.io.submit_wait(&CancellationToken::new(), job).await.map_err(|_| io::Error::other("the core cannot reach its files now"))?;
        job.await.map_err(|_| io::Error::other("the core stopped before it reached the file"))
    }
}

/// Every record has to be right: a file that is wrong in one place may be wrong in others.
fn phones_of(value: serde_json::Value) -> Result<(Vec<Phone>, Option<KeyDigest>), Standing> {
    if let Some(version) = value["version"].as_u64().filter(|version| *version > u64::from(VERSION)) {
        return Err(Standing::Unusable(format!("a newer version of Coy wrote it (version {version})")));
    }
    let document: Document = serde_json::from_value(value).map_err(|error| Standing::Damaged(error.to_string()))?;
    if document.version != VERSION {
        return Err(Standing::Damaged(format!("there is no version {}", document.version)));
    }
    let phones = document.phones;
    let each_once = |at: usize, phone: &Phone| !phones[..at].iter().any(|other| other.id == phone.id || other.key == phone.key);
    let named = |phone: &Phone| clean_name(&phone.name).as_ref() == Some(&phone.name) && clean_name(&phone.model).unwrap_or_default() == phone.model;
    if phones.len() > MAX_PHONES || !phones.iter().enumerate().all(|(at, phone)| each_once(at, phone) && named(phone)) {
        return Err(Standing::Damaged("a phone in it is not as Coy writes it".to_owned()));
    }
    Ok((phones, document.host))
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "a test looks at the files beside the code under test")]
mod tests {
    use mixdog_reach_wire::Signer as _;
    use mixdog_reach_wire::SoftwareKey;
    use serde_json::json;

    use super::*;

    fn phone(name: &str) -> Phone {
        let key = SoftwareKey::generate().unwrap().public_key();
        Phone {
            id: AssociationId::random().unwrap(),
            key,
            name: name.to_owned(),
            model: "SM-F966N".to_owned(),
            paired_at: 5,
            last_seen_at: None,
            last_came_at: None,
        }
    }

    fn file(data: &Path) -> PhonesFile {
        PhonesFile::new(data, mixdog_rt::testing::tokens().durability_io)
    }

    #[tokio::test]
    async fn phones_come_back_from_the_file_and_nobody_else_reads_it() {
        let data = tempfile::tempdir().unwrap();
        let file = file(data.path());
        assert_eq!(file.load().await, (Vec::new(), Standing::Good, None), "no file is no phone");
        let phones = vec![phone("내 휴대폰"), Phone { last_seen_at: Some(9), ..phone("Tablet") }];
        file.store(phones.clone(), false, None, false).await.unwrap();
        assert_eq!(file.load().await, (phones, Standing::Good, None));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(std::fs::metadata(&file.path).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(std::fs::metadata(file.path.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn writing_the_phones_replaces_a_link_without_touching_its_target() {
        let data = tempfile::tempdir().unwrap();
        let file = file(data.path());
        let target = data.path().join("other");
        std::fs::write(&target, "leave this alone").unwrap();
        std::fs::create_dir_all(file.path.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&target, &file.path).unwrap();
        let phones = vec![phone("a")];
        file.store(phones.clone(), false, None, false).await.unwrap();
        assert!(std::fs::symlink_metadata(&file.path).unwrap().is_file());
        assert_eq!(std::fs::read_to_string(target).unwrap(), "leave this alone");
        assert_eq!(file.load().await, (phones, Standing::Good, None));
    }

    /// Whatever is wrong with the file: nobody gets in, it says so, and it is not touched. The next pairing keeps it aside.
    #[tokio::test]
    async fn a_damaged_file_lets_nobody_in_and_is_kept() {
        let good = serde_json::to_value(Document { version: 1, host: None, phones: vec![phone("a"), phone("b")] }).unwrap();
        let whole = serde_json::to_string(&good).unwrap();
        let changed = |change: &dyn Fn(&mut serde_json::Value)| {
            let mut value = good.clone();
            change(&mut value);
            value.to_string()
        };
        let torn = [
            whole[..whole.len() / 2].to_owned(),
            String::new(),
            "\0\0\0\0".to_owned(),
            "[]".to_owned(),
            "null".to_owned(),
            json!({ "phones": [] }).to_string(),
            changed(&|value| value["version"] = json!(0)),
            changed(&|value| value["phones"][1]["key"] = json!("AAAA")),
            changed(&|value| value["phones"][1]["key"] = value["phones"][0]["key"].clone()),
            changed(&|value| value["phones"][1]["id"] = value["phones"][0]["id"].clone()),
            changed(&|value| value["phones"][1]["name"] = json!("b\u{202e}")),
            changed(&|value| value["phones"][0]["pairedAt"] = json!("yesterday")),
        ];
        for text in torn {
            let data = tempfile::tempdir().unwrap();
            let file = file(data.path());
            std::fs::create_dir_all(file.path.parent().unwrap()).unwrap();
            std::fs::write(&file.path, &text).unwrap();
            // An older copy, as another state file of the core would have one.
            std::fs::write(file.path.with_extension("json.bak"), &whole).unwrap();
            let (phones, standing, _) = file.load().await;
            assert!(phones.is_empty() && matches!(standing, Standing::Damaged(_)), "{text:?}: {phones:?} {standing:?}");
            assert_eq!(std::fs::read_to_string(&file.path).unwrap(), text, "looking at it does not change it");

            let new = vec![phone("c")];
            file.store(new.clone(), true, None, false).await.unwrap();
            assert_eq!(file.load().await, (new, Standing::Good, None));
            let names = std::fs::read_dir(file.path.parent().unwrap()).unwrap().map(|entry| entry.unwrap().path());
            let aside = names.filter(|path| path.to_string_lossy().contains("phones.json.corrupt-")).collect::<Vec<_>>();
            assert_eq!(aside.iter().map(|path| std::fs::read_to_string(path).unwrap()).collect::<Vec<_>>(), [text]);
        }
    }

    #[tokio::test]
    async fn a_newer_cores_file_is_not_read_as_this_ones() {
        let data = tempfile::tempdir().unwrap();
        let file = file(data.path());
        std::fs::create_dir_all(file.path.parent().unwrap()).unwrap();
        std::fs::write(&file.path, json!({ "version": 2, "phones": { "new": "shape" } }).to_string()).unwrap();
        assert!(matches!(file.load().await, (none, Standing::Unusable(_), _) if none.is_empty()));
    }

    #[tokio::test]
    async fn a_file_that_cannot_be_read_is_not_taken_for_none() {
        let data = tempfile::tempdir().unwrap();
        let file = file(data.path());
        // A folder in its place fails to read for every user, root too.
        std::fs::create_dir_all(&file.path).unwrap();
        assert!(matches!(file.load().await, (none, Standing::Unusable(_), _) if none.is_empty()));
    }

    // On Linux the temporary filename adds 25 bytes, the quarantine suffix only 22.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_failed_removal_sets_the_old_file_aside() {
        let data = tempfile::tempdir().unwrap();
        let mut file = file(data.path());
        file.path = data.path().join("p".repeat(232));
        let kept = phone("kept");
        let old = json!({"version":1,"phones":[kept,phone("removed")]}).to_string();
        std::fs::write(&file.path, &old).unwrap();
        assert_eq!(file.load().await.0.len(), 2);
        assert!(file.store(vec![kept], false, None, true).await.is_err());
        assert!(file.load().await.0.is_empty());
        let aside = std::fs::read_dir(data.path()).unwrap().next().unwrap().unwrap().path();
        assert_eq!(std::fs::read_to_string(aside).unwrap(), old);
    }
}
