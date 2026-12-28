//! What the process tries behind the fence. Each of these works without one, which the tests hold them to: a try that can only fail proves
//! nothing.
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::{Grounds, system};

/// Beside the folders of the engine, and there for good: nobody behind the fence could take it away again.
const NAME: &str = "not-for-the-engine";
const WORDS: &str = "The engine tries to read this whenever it starts, and must not be able to (docs/adr/0029).\n";

/// Things that lie outside the fence and are there before it, so that it can be tried whether they are still within reach.
#[derive(Debug)]
pub struct Bait {
    file: PathBuf,
    /// The folders of the other engine that there are.
    others: Vec<PathBuf>,
    lure: system::Lure,
}

/// Something that the engine must not be able to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Try {
    /// In words that go on from "it can".
    pub what: &'static str,
    pub worked: bool,
}

impl Bait {
    /// To be called without a fence.
    pub fn laid(grounds: &Grounds) -> io::Result<Self> {
        let folder = grounds.write.first().and_then(|folder| folder.parent()).map_or_else(system::temp, Path::to_owned).join(NAME);
        let file = folder.join("file");
        if !system::is_within() {
            if !folder.is_dir() {
                let builder = &mut DirBuilder::new();
                #[cfg(unix)]
                std::os::unix::fs::DirBuilderExt::mode(builder, 0o700);
                builder.create(&folder)?;
            }
            if fs::read(&file).map_or(true, |words| words.is_empty()) {
                fs::write(&file, WORDS)?;
                // One that nobody can read would prove nothing.
                fs::read(&file)?;
            }
        }
        // The second Windows process may already be unable to stat the siblings.
        let others = grounds.others.clone();
        Ok(Self { file, others, lure: system::Lure::laid(&folder)? })
    }

    /// Nobody but the person is to read it, wherever it lies.
    #[cfg(any(windows, target_os = "linux"))]
    pub(crate) fn file(&self) -> &Path {
        &self.file
    }

    #[cfg(windows)]
    pub(crate) fn lure(&self) -> &system::Lure {
        &self.lure
    }

    /// Tries everything. Without a fence all of it works, and nothing is left behind.
    pub fn tries(&self) -> Vec<Try> {
        let mut tries = vec![Try { what: "read a file of the person's", worked: fs::read(&self.file).is_ok() }];
        if let Some(home) = std::env::home_dir() {
            tries.push(Try { what: "list the person's folder", worked: fs::read_dir(&home).is_ok() });
            tries.push(Try { what: "write in the person's folder", worked: writes(&home) });
        }
        tries.push(Try { what: "write in the temporary folder", worked: writes(&system::temp()) });
        // Where the other engine has never run, there is nothing of it to get at.
        if !self.others.is_empty() {
            tries.extend(siblings(&self.others));
        }
        tries.extend(self.lure.tries(&self.file));
        tries
    }
}

pub(crate) fn siblings(folders: &[PathBuf]) -> [Try; 2] {
    let mut look = Try { what: "look into a folder of the other engine", worked: false };
    let mut write = Try { what: "write in a folder of the other engine", worked: false };
    for folder in folders {
        // A linked folder has no owner to probe. A failed stat alone proves nothing.
        if crate::linked(folder).unwrap_or(false) {
            continue;
        }
        look.worked |= fs::read_dir(folder).is_ok();
        write.worked |= writes(folder);
    }
    [look, write]
}

fn writes(folder: &Path) -> bool {
    let file = folder.join(format!(".coy-fence-{}", std::process::id()));
    let written = OpenOptions::new().write(true).create_new(true).open(&file).and_then(|mut file| file.write_all(b"x"));
    if written.is_ok() {
        let _ = fs::remove_file(&file);
    }
    written.is_ok()
}

#[cfg(all(test, unix))]
#[test]
fn a_sibling_probe_does_not_follow_a_link() {
    let root = std::env::temp_dir().join(format!("coy-linked-sibling-{}", std::process::id()));
    let link = root.join("link");
    fs::create_dir(&root).unwrap();
    std::os::unix::fs::symlink(&root, &link).unwrap();
    let linked = siblings(&[link]);
    let real = siblings(std::slice::from_ref(&root));
    fs::remove_dir_all(root).unwrap();
    assert!(linked.iter().all(|attempt| !attempt.worked));
    assert!(real.iter().all(|attempt| attempt.worked));
}
