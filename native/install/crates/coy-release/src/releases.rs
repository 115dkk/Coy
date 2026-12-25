//! Which version comes next: GitHub's list of the releases, and Coy's rules for it.
use crate::{Error, Version, version};
use serde::Deserialize;
use std::time::Duration;

/// The repository, written as in the proofs, which tell capital letters from small ones.
pub(crate) const REPOSITORY: &str = "https://github.com/115dkk/Coy";
/// The newest thirty. The runtimes that the core downloads are releases of the same repository, and are among them.
const LIST: &str = "https://api.github.com/repos/115dkk/Coy/releases?per_page=30";
/// The newest one that is neither a draft nor a trial. With eight trials a day it is not on the list any more after four days.
const LATEST: &str = "https://api.github.com/repos/115dkk/Coy/releases/latest";

/// A version that can be had, with the files of it for this system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// The owner calls it a trial, whatever its number says.
    pub trial: bool,
    pub archive: Asset,
    pub proof: Asset,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub size: u64,
}

impl Release {
    /// Where a person reads what is new, and gets the version by hand.
    pub fn page(&self) -> String {
        format!("{REPOSITORY}/releases/tag/v{}", self.version)
    }

    pub(crate) fn address(&self, asset: &Asset) -> String {
        format!("{REPOSITORY}/releases/download/v{}/{}", self.version, asset.name)
    }
}

/// What asking for a newer version brought.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    pub answer: Answer,
    /// So long to wait before the next time.
    pub again: Duration,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Newer(Release),
    /// There is nothing newer for this person.
    Newest,
    /// It could not be found out. A person hears of it only who asked by pressing a button.
    Unknown(Error),
}

/// The system that an archive is for, as its name says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct System {
    pub key: &'static str,
    pub ending: &'static str,
}

impl System {
    pub const HERE: Self = if cfg!(all(windows, target_arch = "x86_64")) {
        Self { key: "win32-x64", ending: "zip" }
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Self { key: "linux-x64", ending: "tar.gz" }
    } else {
        // No release has a file of this name, so there is never a newer version.
        Self { key: "none", ending: "none" }
    };

    /// The folder that everything in the archive lies in.
    pub fn folder(self, version: &Version) -> String {
        format!("coy-{version}-{}", self.key)
    }

    pub fn archive(self, version: &Version) -> String {
        format!("{}.{}", self.folder(version), self.ending)
    }
}

pub(crate) fn proof(version: &Version) -> String {
    format!("coy-{version}.sigstore.json")
}

/// What an archive is called while it comes down.
pub(crate) fn part(archive: &str) -> String {
    format!("{archive}.part")
}

/// The version that a file in `downloads` belongs to, if it has a name that only Coy gives there.
pub(crate) fn download_of(name: &str, system: System) -> Option<Version> {
    let rest = name.strip_prefix("coy-")?;
    let archive = format!("-{}.{}", system.key, system.ending);
    // The last one is a proof while it is written down.
    let endings = [&part(&archive), &archive, ".sigstore.json", ".sigstore.json.new"];
    endings.into_iter().find_map(|ending| version(rest.strip_suffix(ending)?))
}

/// A release as GitHub lists it.
#[derive(Deserialize)]
struct Listed {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<ListedAsset>,
}

#[derive(Deserialize)]
struct ListedAsset {
    name: String,
    size: u64,
    /// `uploaded`, or `starter` for one whose bytes are still missing.
    state: String,
}

/// Whether this version is on trial, and whoever has it tries the others that are. All below 1.0.0 are, as release-plan.mjs has it, though from
/// 0.1.0 on their numbers do not say so.
pub(crate) fn tries(from: &Version) -> bool {
    !from.pre.is_empty() || from.major == 0
}

/// Where GitHub says what can follow on `from`.
pub(crate) fn asked_at(from: &Version) -> &'static str {
    if tries(from) { LIST } else { LATEST }
}

/// The versions in GitHub's answer from `address` that somebody on this system can get. An entry that cannot be read is passed over, because
/// the others are none the worse for it.
pub(crate) fn read(answer: &[u8], address: &str, system: System) -> Result<Vec<Release>, serde_json::Error> {
    let listed: Vec<serde_json::Value> = if address == LATEST {
        vec![serde_json::Map::deserialize(&mut serde_json::Deserializer::from_slice(answer))?.into()]
    } else {
        serde_json::from_slice(answer)?
    };
    Ok(listed.into_iter().filter_map(|listed| release(serde_json::from_value(listed).ok()?, system)).collect())
}

fn release(listed: Listed, system: System) -> Option<Release> {
    // `voice-runtime-v1.10.2` and `runtime-v0.4.2` are something else.
    let version = version(listed.tag_name.strip_prefix('v')?)?;
    let asset = |name: String| {
        let found = listed.assets.iter().find(|asset| asset.name == name && asset.state == "uploaded")?;
        Some(Asset { name, size: found.size })
    };
    if listed.draft {
        return None;
    }
    // The versions up to 0.1.0-pre.22 have no proof, so nobody gets them this way.
    Some(Release { archive: asset(system.archive(&version))?, proof: asset(proof(&version))?, trial: listed.prerelease, version })
}

/// The version that follows on `from`: the newest one, and for somebody who has a stable version the newest stable one. Never an older one, and
/// none that has failed here.
pub(crate) fn next<'a>(releases: &'a [Release], from: &Version, failed: &[Version]) -> Option<&'a Release> {
    let stable = |release: &Release| release.version.pre.is_empty() && !release.trial;
    releases
        .iter()
        .filter(|release| release.version > *from && !failed.contains(&release.version))
        .filter(|release| tries(from) || stable(release))
        .max_by(|a, b| a.version.cmp(&b.version))
}
