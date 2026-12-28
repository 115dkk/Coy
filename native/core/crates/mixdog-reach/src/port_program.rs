//! A program whose path stays the same when the core gets a new version.
use crate::listen::BindError;
use mixdog_fsio as fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::{Program, open};

/// How often in a row the program may fail before the core listens by itself.
const TRIES: u32 = 5;

/// Whether the program is tried again after one more failure.
fn tries_again(failures: &mut u32) -> bool {
    *failures += 1;
    *failures < TRIES
}

fn frame(input: &mut impl Read) -> io::Result<(u8, Vec<u8>)> {
    let mut header = [0; 3];
    input.read_exact(&mut header)?;
    let [kind, lo, hi] = header;
    let mut body = vec![0; usize::from(u16::from_le_bytes([lo, hi]))];
    input.read_exact(&mut body)?;
    Ok((kind, body))
}

fn greeting(input: &mut impl Read, port: u16) -> Result<(), BindError> {
    let mut magic = [0; 4];
    input.read_exact(&mut magic).map_err(BindError::System)?;
    if &magic != b"CPT1" {
        return Err(BindError::System(io::Error::other("unknown coy-port protocol")));
    }
    let (kind, body) = frame(input).map_err(BindError::System)?;
    match (kind, body.as_slice()) {
        (b'L', []) => Ok(()),
        (b'T', []) => Err(BindError::Taken(port)),
        (b'F', [a, b, c, d]) => Err(BindError::System(io::Error::from_raw_os_error(i32::from_le_bytes([*a, *b, *c, *d])))),
        _ => Err(BindError::System(io::Error::other("invalid coy-port greeting"))),
    }
}

fn receive<S>(input: &mut impl Read, output: &mut impl Write, import: impl Fn(&[u8]) -> io::Result<S>, mut take: impl FnMut(S) -> bool) -> io::Result<()> {
    loop {
        let (kind, body) = frame(input)?;
        let (b'S', Some((seq, info))) = (kind, body.split_at_checked(4)) else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        let socket = import(info);
        output.write_all(seq)?;
        output.flush()?;
        match socket {
            Ok(socket) => {
                if !take(socket) {
                    return Ok(());
                }
            }
            Err(error) => tracing::warn!(%error, "a phone socket could not be opened"),
        }
    }
}

struct Files<'a, P>(&'a P);

impl<P: fs::WriteProof> Files<'_, P> {
    fn home_of(&self, core: &Path) -> Option<PathBuf> {
        let folder = core.parent()?;
        let version = folder.parent()?;
        let versions = version.parent()?;
        let home = versions.parent()?;
        if !core.file_name()?.eq_ignore_ascii_case("coyd.exe")
            || !folder.file_name()?.eq_ignore_ascii_case("core")
            || !versions.file_name()?.eq_ignore_ascii_case("versions")
            || !semver::Version::parse(version.file_name()?.to_str()?).ok()?.build.is_empty()
        {
            return None;
        }
        fs::is_file(self.0, home.join("state.json")).then(|| home.to_owned())
    }

    /// Whether the home is for all accounts of the computer. Then only the setup writes there (docs/adr/0028).
    fn is_shared(&self, home: &Path) -> bool {
        let state = fs::read(self.0, home.join("state.json")).ok().and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
        state.is_some_and(|state| state["shared"] == true)
    }

    fn put_in_place(&self, from: &Path, to: &Path) -> io::Result<()> {
        let lane = self.0;
        let bytes = fs::read(lane, from)?;
        // Serialize the entire exchange, including rollback and cleanup, with other cores and setup.
        // The home's existing lock stays put even when the image it protects is renamed.
        let lock = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(lane, to.with_file_name("state.lock"))?;
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            match lock.try_lock(lane) {
                Ok(()) => break,
                Err(std::fs::TryLockError::Error(error)) => return Err(error),
                Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() >= until => return Err(io::ErrorKind::WouldBlock.into()),
                Err(_) => fs::sleep(lane, std::time::Duration::from_millis(10)),
            }
        }
        let present = match fs::read(lane, to) {
            Ok(current) if current == bytes => {
                self.tidy(to);
                return Ok(());
            }
            Ok(_) => true,
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(error),
        };
        let new = to.with_extension("exe.new");
        let _ = fs::remove_file(lane, &new);
        let mut file = fs::File::create_new(lane, &new)?;
        let result = (|| {
            file.write_all(&bytes)?;
            file.sync_all(lane)?;
            drop(file);
            let mut old = to.with_extension("exe.old");
            if present {
                let mut n = 0;
                while fs::exists(lane, &old)? {
                    n += 1;
                    old = to.with_extension(format!("exe.old{n}"));
                }
                fs::rename_new(lane, to, &old)?;
            }
            if let Err(error) = fs::rename_new(lane, &new, to) {
                if present {
                    fs::rename_new(lane, &old, to)?;
                }
                return Err(error);
            }
            self.tidy(to);
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(lane, new);
        }
        result
    }

    fn tidy(&self, to: &Path) {
        let Ok(entries) = fs::read_dir(self.0, to.with_file_name(".")) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if let Some(number) = name.to_str().and_then(|name| name.strip_prefix("coy-port.exe.old"))
                && number.bytes().all(|b| b.is_ascii_digit())
            {
                let _ = fs::remove_file(self.0, entry.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_greeting_distinguishes_taken_from_failed_or_incompatible() {
        assert!(greeting(&mut &b"CPT1L\0\0"[..], 80).is_ok());
        assert!(matches!(greeting(&mut &b"CPT1T\0\0"[..], 80), Err(BindError::Taken(80))));
        assert!(matches!(greeting(&mut &b"CPT1F\x04\0\x34\x12\0\0"[..], 80), Err(BindError::System(e)) if e.raw_os_error() == Some(0x1234)));
        for bad in [b"CPT2L\0\0".as_slice(), b"CPT1L\x01\0x", b"CPT1F\x04\0", b"CPT1S\0\0"] {
            assert!(matches!(greeting(&mut &bad[..], 80), Err(BindError::System(_))));
        }
    }

    #[test]
    fn a_program_that_fails_is_tried_again_before_the_core_listens_itself() {
        let mut failures = 0;
        let tried = std::iter::from_fn(|| tries_again(&mut failures).then_some(())).count();
        assert_eq!(tried as u32, TRIES - 1);
    }

    #[test]
    fn a_home_for_all_accounts_says_so() {
        let folder = tempfile::tempdir().unwrap();
        let files = Files(&fs::Unlaned);
        for (state, shared) in [("{\"current\":\"1.0.0\",\"shared\":true}", true), ("{\"shared\":false}", false), ("{}", false), ("half a fi", false)] {
            fs::write(files.0, folder.path().join("state.json"), state).unwrap();
            assert_eq!(files.is_shared(folder.path()), shared, "{state}");
        }
    }

    #[test]
    fn even_a_failed_import_gets_its_answer() {
        let mut answers = Vec::new();
        let mut frames = &b"S\x05\0abcd!S\x06\0efghok"[..];
        let mut heard = Vec::new();
        let _ = receive(
            &mut frames,
            &mut answers,
            |bytes| {
                if bytes != b"ok" {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                Ok(42)
            },
            |socket| {
                heard.push(socket);
                true
            },
        );
        assert_eq!(answers, b"abcdefgh");
        assert_eq!(heard, [42]);
    }

    #[test]
    fn only_the_installed_core_has_a_home() {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path();
        let files = Files(&fs::Unlaned);
        let core = home.join("versions/1.0.2-pre.1/core/coyd.exe");
        assert_eq!(files.home_of(&core), None);
        let state = home.join("state.json");
        fs::create_dir(files.0, &state).unwrap();
        assert_eq!(files.home_of(&core), None);
        fs::remove_dir(files.0, &state).unwrap();
        fs::write(files.0, &state, b"{}").unwrap();
        assert_eq!(files.home_of(&core).as_deref(), Some(home));
        assert_eq!(files.home_of(&home.join("VERSIONS/2.0.0/CORE/COYD.EXE")).as_deref(), Some(home));
        for wrong in [
            "coyd.exe",
            "core/coyd.exe",
            "1.2.3/core/coyd.exe",
            "other/1.2.3/core/coyd.exe",
            "versions/core/coyd.exe",
            "versions/1.2/core/coyd.exe",
            "versions/v1.2.3/core/coyd.exe",
            "versions/1.2.3+build/core/coyd.exe",
            "versions/01.2.3/core/coyd.exe",
            "versions/1.2.3/coyd.exe",
            "versions/1.2.3/bin/coyd.exe",
            "versions/1.2.3/core/bin/coyd.exe",
            "versions/1.2.3/core/coy.exe",
        ] {
            assert_eq!(files.home_of(&home.join(wrong)), None, "{wrong}");
        }
    }

    #[test]
    fn the_program_is_whole_and_equal_bytes_keep_the_same_file() {
        let folder = tempfile::tempdir().unwrap();
        let files = Files(&fs::Unlaned);
        let from = folder.path().join("from");
        let to = folder.path().join("coy-port.exe");
        let old = folder.path().join("coy-port.exe.old");
        let other = folder.path().join("coy-port.exe.old-not-ours");
        fs::write(files.0, &from, b"one").unwrap();
        files.put_in_place(&from, &to).unwrap();
        assert_eq!(fs::read(files.0, &to).unwrap(), b"one");
        let link = folder.path().join("same");
        fs::hard_link(files.0, &to, &link).unwrap();
        files.put_in_place(&from, &to).unwrap();
        fs::write(files.0, &link, b"still linked").unwrap();
        assert_eq!(fs::read(files.0, &to).unwrap(), b"still linked");
        fs::create_dir(files.0, &old).unwrap();
        fs::write(files.0, &other, b"leave").unwrap();
        fs::write(files.0, folder.path().join("coy-port.exe.old3"), b"gone").unwrap();
        fs::write(files.0, &from, b"two").unwrap();
        files.put_in_place(&from, &to).unwrap();
        assert_eq!(fs::read(files.0, &to).unwrap(), b"two");
        assert_eq!(fs::read(files.0, &link).unwrap(), b"still linked");
        assert!(fs::is_dir(files.0, old));
        assert!(fs::is_file(files.0, other));
        assert!(!fs::exists(files.0, folder.path().join("coy-port.exe.old3")).unwrap());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn an_unwritable_folder_cannot_take_the_program() {
        let folder = tempfile::tempdir().unwrap();
        let files = Files(&fs::Unlaned);
        let from = folder.path().join("from");
        fs::write(files.0, &from, b"one").unwrap();
        // Even a root test runner cannot create a file in its proc directory.
        assert!(files.put_in_place(&from, Path::new("/proc/self/coy-port.exe")).is_err());
    }

    #[test]
    fn two_cores_leave_one_whole_program() {
        let folder = tempfile::tempdir().unwrap();
        let to = folder.path().join("coy-port.exe");
        std::thread::scope(|scope| {
            for name in ["first", "second"] {
                let from = folder.path().join(name);
                let to = &to;
                fs::write(&fs::Unlaned, &from, name).unwrap();
                scope.spawn(move || Files(&fs::Unlaned).put_in_place(&from, to).unwrap());
            }
        });
        assert!(matches!(fs::read_to_string(&fs::Unlaned, to).unwrap().as_str(), "first" | "second"));
    }
}
