//! The note of what was taken over: which engine has which site, and since when. It holds no value and no name of a cookie.

use std::io;
use std::path::Path;

use mixdog_app_protocol::v2::browser_sign_ins::BrowserSignIn;
use mixdog_app_protocol::v2::browser_sign_ins::BrowserSignInTarget;
use mixdog_app_protocol::v2::browser_surface::BrowserSurfaceEngine;
use mixdog_fsio::WriteProof;
use mixdog_statefile::Opts;
use serde::Deserialize;
use serde::Serialize;

pub(super) const TARGETS: [BrowserSignInTarget; 2] = [BrowserSignInTarget::Agents, BrowserSignInTarget::Person];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Record {
    sites: Vec<Taken>,
    /// Taken away again, while the engine could not write that down.
    to_forget: Vec<Mark>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Taken {
    site: String,
    engines: Vec<Has>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Has {
    engine: BrowserSurfaceEngine,
    at: i64,
    /// False while an engine with pages open has it in memory alone.
    written: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Mark {
    site: String,
    engine: BrowserSurfaceEngine,
}

fn target_of(engine: BrowserSurfaceEngine) -> BrowserSignInTarget {
    match engine {
        BrowserSurfaceEngine::Agent | BrowserSurfaceEngine::AgentGecko => BrowserSignInTarget::Agents,
        BrowserSurfaceEngine::Here | BrowserSurfaceEngine::Web | BrowserSurfaceEngine::Gecko => BrowserSignInTarget::Person,
    }
}

impl Record {
    pub fn read(lane: &impl WriteProof, file: &Path) -> Self {
        let note = mixdog_statefile::read_json(lane, file, None, &Opts::default());
        note.ok().flatten().and_then(|note| serde_json::from_value(note).ok()).unwrap_or_default()
    }

    pub fn write(&self, lane: &impl WriteProof, file: &Path) -> io::Result<()> {
        let folder = file.parent().ok_or(io::ErrorKind::InvalidInput)?;
        mixdog_statefile::create_private_dir_all(lane, folder)?;
        let opts = Opts { secret: true, ..Opts::default() };
        mixdog_statefile::write_json(lane, file, &serde_json::to_value(self)?, &opts).map(drop).map_err(io::Error::other)
    }

    /// As the desktop is told.
    pub fn rows(&self) -> Vec<BrowserSignIn> {
        let row = |taken: &Taken| BrowserSignIn {
            site: taken.site.clone(),
            targets: TARGETS.into_iter().filter(|target| taken.engines.iter().any(|has| target_of(has.engine) == *target)).collect(),
            at: taken.engines.iter().map(|has| has.at).max().unwrap_or_default(),
            pending: taken.engines.iter().any(|has| !has.written),
        };
        self.sites.iter().map(row).collect()
    }

    pub fn to_forget(&self, engine: BrowserSurfaceEngine) -> impl Iterator<Item = &str> {
        self.to_forget.iter().filter(move |mark| mark.engine == engine).map(|mark| mark.site.as_str())
    }

    pub fn took(&mut self, site: &str, engine: BrowserSurfaceEngine, at: i64, written: bool) {
        self.forgotten(site, engine);
        let has = Has { engine, at, written };
        match self.sites.iter_mut().find(|taken| taken.site == site) {
            Some(taken) => {
                taken.engines.retain(|has| has.engine != engine);
                taken.engines.push(has);
            }
            None => self.sites.push(Taken { site: site.to_owned(), engines: vec![has] }),
        }
    }

    /// The engine has written what it took at that time. If it was given the site again since then, that is not said of the second time.
    pub fn wrote(&mut self, site: &str, engine: BrowserSurfaceEngine, at: i64) {
        for taken in self.sites.iter_mut().filter(|taken| taken.site == site) {
            taken.engines.iter_mut().filter(|has| has.engine == engine && has.at == at).for_each(|has| has.written = true);
        }
    }

    /// The site goes from the row of this target. The engines that may have it are to forget it: those that are `there`, and any that was given it
    /// and is not installed now, whose profile stays on the disk.
    pub fn forget(&mut self, site: &str, target: BrowserSignInTarget, there: &[BrowserSurfaceEngine]) {
        let mut engines = there.to_vec();
        for taken in self.sites.iter_mut().filter(|taken| taken.site == site) {
            engines.extend(taken.engines.extract_if(.., |has| target_of(has.engine) == target).map(|has| has.engine));
        }
        self.sites.retain(|taken| !taken.engines.is_empty());
        for engine in engines {
            let mark = Mark { site: site.to_owned(), engine };
            if !self.to_forget.contains(&mark) {
                self.to_forget.push(mark);
            }
        }
    }

    pub fn forgotten(&mut self, site: &str, engine: BrowserSurfaceEngine) {
        self.to_forget.retain(|mark| mark.site != site || mark.engine != engine);
    }

    pub fn clear(&mut self, target: BrowserSignInTarget) {
        for taken in &mut self.sites {
            taken.engines.retain(|has| target_of(has.engine) != target);
        }
        self.sites.retain(|taken| !taken.engines.is_empty());
        self.to_forget.retain(|mark| target_of(mark.engine) != target);
    }
}

/// Deletes the copies of Firefox's cookies that a core left behind when it was killed while it read one.
pub(super) fn sweep(lane: &impl WriteProof, folder: &Path) {
    let Ok(entries) = mixdog_fsio::read_dir(lane, folder) else { return };
    for entry in entries.flatten().filter(|entry| entry.file_name().to_string_lossy().starts_with(super::firefox::COPY)) {
        let _ = mixdog_fsio::remove_dir_all(lane, entry.path());
    }
}
