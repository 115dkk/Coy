//! Unpacking. The archive is one that Coy's workflow made, and is treated as if it came from anybody: a mistake there must not become files
//! outside of the version's folder here. So no name leads out of the folder, there are no links and no devices, no two names that Windows
//! takes for one, and an end to the number and the size of the files. Whatever is refused, all of it is.
//!
//! Zip and tar say the same things in different ways, so what is allowed is decided in one place, by [`Folder`].
use crate::error::writing;
use crate::room::Room;
use crate::{Archive, Error, Stop, step};
use coy_home::sync_folder;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

/// Version 0.1.0-pre.23 has 40 files and folders, and 674 MB.
const MANY: usize = 10_000;
pub const LARGE: u64 = 8 << 30;
const DEEP: usize = 16;
/// Windows has programs that open no path over 260 characters, and the folder of a person comes before this.
const LONG: usize = 180;
/// More than any name takes, for a tar's entry that holds one.
const NAME_AT_MOST: u64 = 8 * 1024;
/// Tar fills its last block up, which has 10 KB if nobody says otherwise.
const ZEROS_AT_MOST: u64 = 1 << 20;

/// Unpacks into `to`, which has to be there and empty. Everything is on the disk when this comes back. `seen` hears how many bytes of how many
/// are through.
pub fn unpack(archive: Archive, to: &Path, room: Room, stop: &Stop, seen: &mut dyn FnMut(u64, u64)) -> Result<(), Error> {
    let (version, lost) = (archive.proven().version.clone(), archive.lost());
    let mut folder = Folder {
        root: to,
        top: archive.proven().system.folder(&version),
        there: HashMap::new(),
        folders: vec![to.to_owned()],
        bytes: 0,
        of: 0,
        room,
        stop,
        seen,
        buffer: vec![0; 256 * 1024],
    };
    let unpacked = if archive.proven().system.ending == "zip" { unzip(archive, &mut folder) } else { untar(archive, &mut folder) };
    unpacked.map_err(|error| match error {
        Refused::By(error) => error,
        Refused::Odd(why) => {
            log::warn!("the archive of {version}: {why}");
            Error::Unfit
        }
        Refused::Unreadable(error) => {
            log::warn!("the archive of {version}: {error}");
            if lost.load(Ordering::Relaxed) { Error::Damaged } else { Error::Unfit }
        }
    })?;
    // A tar said beforehand how much it has together with what it says about its files.
    (folder.seen)(folder.bytes, folder.bytes);
    // The names of the files, each folder after what is in it.
    folder.folders.iter().rev().try_for_each(|made| sync_folder(made).map_err(writing(made)))
}

enum Refused {
    By(Error),
    /// The archive holds something that no archive of Coy's does.
    Odd(String),
    Unreadable(io::Error),
}

fn odd<T>(why: impl Into<String>) -> Result<T, Refused> {
    Err(Refused::Odd(why.into()))
}

fn unzip(mut archive: Archive, folder: &mut Folder) -> Result<(), Refused> {
    use zip::result::ZipError;
    let unreadable = |error| match error {
        ZipError::Io(error) => Refused::Unreadable(error),
        error => Refused::Odd(error.to_string()),
    };
    let mut zip = zip::ZipArchive::new(&mut archive).map_err(unreadable)?;
    // Of two files with one name only the last is in the list.
    if zip.has_duplicate_names() {
        return odd("two files have one name");
    }
    folder.expects(zip.len(), zip.decompressed_size().and_then(|size| u64::try_from(size).ok()).unwrap_or(u64::MAX))?;
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).map_err(unreadable)?;
        let Ok(name) = std::str::from_utf8(entry.name_raw()) else { return odd("a name is not UTF-8") };
        // Windows' own tools have written both.
        let name = name.replace('\\', "/");
        // Archives that were made on Unix say what a file is. The ones of Windows leave it empty.
        const KIND: u32 = 0o170_000;
        let kind = entry.unix_mode().unwrap_or(0) & KIND;
        let is_folder = name.ends_with('/');
        if entry.is_symlink() || !(kind == 0 || kind == if is_folder { 0o040_000 } else { 0o100_000 }) {
            return odd(format!("{name:?} is neither a file nor a folder"));
        }
        if is_folder {
            folder.folder(&name)?;
        } else {
            let (size, runs) = (entry.size(), entry.unix_mode().unwrap_or(0) & 0o111 != 0);
            folder.file(&name, size, runs, &mut entry)?;
        }
    }
    Ok(())
}

fn untar(mut archive: Archive, folder: &mut Folder) -> Result<(), Refused> {
    // The last four bytes of a gzip file are the size of what is in it, up to 4 GB. If that is a lie, the room is looked after file by file.
    let mut size = [0; 4];
    archive.seek(SeekFrom::End(-4)).and_then(|_| archive.read_exact(&mut size)).and_then(|()| archive.rewind()).map_err(Refused::Unreadable)?;
    folder.expects(0, u64::from(u32::from_le_bytes(size)))?;
    let mut tar = tar::Archive::new(flate2::read::MultiGzDecoder::new(archive));
    // Raw, because otherwise the library reads a long name into memory whatever its length, and follows what an entry says about the next one
    // in more ways than are looked at here.
    let entries = tar.entries().map_err(Refused::Unreadable)?.raw(true);
    let mut long_name: Option<Vec<u8>> = None;
    for entry in entries {
        let mut entry = entry.map_err(Refused::Unreadable)?;
        let (kind, size) = (entry.header().entry_type(), entry.size());
        // GNU tar puts a name over 100 characters into an entry of its own, before the file's.
        if kind.is_gnu_longname() {
            if long_name.is_some() || size > NAME_AT_MOST {
                return odd("a name is out of its place, or too long");
            }
            let mut name = Vec::new();
            entry.read_to_end(&mut name).map_err(Refused::Unreadable)?;
            name.truncate(name.iter().position(|&byte| byte == 0).unwrap_or(name.len()));
            long_name = Some(name);
            continue;
        }
        let name = long_name.take().unwrap_or_else(|| entry.path_bytes().into_owned());
        let Ok(name) = String::from_utf8(name) else { return odd("a name is not UTF-8") };
        // The byte itself: the library takes some other kinds for files too.
        match kind.as_byte() {
            b'5' => folder.folder(&name)?,
            b'0' | 0 if !name.ends_with('/') => {
                let runs = entry.header().mode().is_ok_and(|mode| mode & 0o111 != 0);
                folder.file(&name, size, runs, &mut entry)?;
            }
            other => return odd(format!("{name:?} is neither a file nor a folder, but {:?}", char::from(other))),
        }
    }
    if long_name.is_some() {
        return odd("a name has no file");
    }
    // A tar ends before its file does: there are zeros after it, and then the checksum of gzip, which is compared when all is read.
    let mut rest = [0; 4096];
    let mut end = tar.into_inner().take(ZEROS_AT_MOST);
    loop {
        match end.read(&mut rest).map_err(Refused::Unreadable)? {
            0 if end.limit() > 0 => return Ok(()),
            read if read > 0 && rest[..read].iter().all(|&byte| byte == 0) => {}
            _ => return odd("something comes after its end"),
        }
    }
}

/// The folder that an archive is unpacked into, and what is in it so far.
struct Folder<'a> {
    root: &'a Path,
    /// What every name in the archive begins with. It is not part of the version's folder.
    top: String,
    /// Every name that is there, in the form in which Windows compares names, with its own spelling and whether it is a folder.
    there: HashMap<String, (String, bool)>,
    folders: Vec<PathBuf>,
    bytes: u64,
    of: u64,
    room: Room,
    stop: &'a Stop,
    seen: &'a mut dyn FnMut(u64, u64),
    buffer: Vec<u8>,
}

impl Folder<'_> {
    /// So much is to come, as far as the archive says so beforehand.
    fn expects(&mut self, files: usize, bytes: u64) -> Result<(), Refused> {
        if files > MANY || bytes > LARGE {
            return odd(format!("it has {files} files and {bytes} bytes"));
        }
        self.of = bytes;
        self.room.is_there(self.root, bytes).map_err(Refused::By)
    }

    fn folder(&mut self, name: &str) -> Result<(), Refused> {
        // The folder that everything lies in is there: it is the version's own.
        if name.trim_end_matches('/') == self.top {
            return Ok(());
        }
        let parts = self.parts(name.strip_suffix('/').unwrap_or(name))?;
        self.folders_to(&parts).map(drop)
    }

    fn file(&mut self, name: &str, size: u64, runs: bool, from: &mut dyn Read) -> Result<(), Refused> {
        let parts = self.parts(name)?;
        let (last, before) = parts.split_last().expect("a name has a part");
        let path = self.folders_to(before)?.join(last);
        if let Some((same, _)) = self.there.insert(key(&parts), (parts.join("/"), false)) {
            return odd(format!("{name:?} and {same:?} are one file"));
        }
        self.count(name)?;
        if size > LARGE - self.bytes {
            return odd("the files are too large");
        }
        let mut options = File::options();
        // Whatever lies there under another name that means the same, this never writes into it.
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, if runs { 0o755 } else { 0o644 });
        #[cfg(not(unix))]
        let _ = runs;
        let mut file = options.open(&path).map_err(|error| Refused::By(writing(&path)(error)))?;
        let mut left = size;
        while left > 0 {
            self.stop.check().map_err(Refused::By)?;
            let at_most = self.buffer.len().min(usize::try_from(left).unwrap_or(usize::MAX));
            let read = from.read(&mut self.buffer[..at_most]).map_err(Refused::Unreadable)?;
            if read == 0 {
                return odd(format!("{name:?} is shorter than it says"));
            }
            self.room.is_still_there(self.root, self.bytes, read as u64, 0).map_err(Refused::By)?;
            file.write_all(&self.buffer[..read]).map_err(|error| Refused::By(writing(&path)(error)))?;
            step("in the middle of a file");
            left -= read as u64;
            self.bytes += read as u64;
            (self.seen)(self.bytes, self.of.max(self.bytes));
        }
        // The library compares the file with its checksum only at its end, which has to come now.
        if from.read(&mut self.buffer).map_err(Refused::Unreadable)? != 0 {
            return odd(format!("{name:?} is longer than it says"));
        }
        file.sync_all().map_err(|error| Refused::By(writing(&path)(error)))
    }

    /// Makes the folders that are not there yet. Archives do not name them all.
    fn folders_to(&mut self, parts: &[String]) -> Result<PathBuf, Refused> {
        let mut path = self.root.to_owned();
        for depth in 1..=parts.len() {
            let parts = &parts[..depth];
            path.push(&parts[depth - 1]);
            let spelled = parts.join("/");
            match self.there.get(&key(parts)) {
                Some((same, true)) if *same == spelled => continue,
                Some((same, _)) => return odd(format!("{spelled:?} and {same:?} are one")),
                None => {}
            }
            self.count(&spelled)?;
            fs::create_dir(&path).map_err(|error| Refused::By(writing(&path)(error)))?;
            self.there.insert(key(parts), (spelled, true));
            self.folders.push(path.clone());
        }
        Ok(path)
    }

    fn count(&self, name: &str) -> Result<(), Refused> {
        if self.there.len() > MANY { odd(format!("{name:?} is one file too many")) } else { Ok(()) }
    }

    /// The parts of a name below the folder that everything lies in.
    fn parts(&self, name: &str) -> Result<Vec<String>, Refused> {
        let parts: Vec<_> = name.strip_prefix(&self.top).and_then(|rest| rest.strip_prefix('/')).unwrap_or_default().split('/').map(str::to_owned).collect();
        if parts.len() > DEEP || name.len() > LONG || !parts.iter().all(|part| is_plain(part)) {
            return odd(format!("{name:?} is no name for a file of this version"));
        }
        Ok(parts)
    }
}

/// How Windows compares names: without regard to capital letters. This takes a few more for the same than Windows does.
fn key(parts: &[String]) -> String {
    parts.join("/").to_uppercase().to_lowercase()
}

/// Whether this is a name on every system, and means nothing else on any.
fn is_plain(part: &str) -> bool {
    // `NUL`, `nul.txt` and `COM1 .log` are devices in every folder of Windows.
    let device = part.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let numbered = |name: &str| {
        device.strip_prefix(name).is_some_and(|number| matches!(number, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"))
    };
    let is_device = matches!(&*device, "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || numbered("COM") || numbered("LPT");
    // `..` and `.` end with a dot, too.
    !part.is_empty() && !part.ends_with(['.', ' ']) && !is_device && !part.contains(|c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c))
}
