//! Gecko runs with the person's name at low integrity (ADR 0040). Change only the mandatory label, never the access list that the fence sets.

use std::io;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr::null_mut;

use mixdog_fsio::{self as fs, File, WriteProof};
use windows_sys::Win32::Foundation::{ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION, LocalFree};
use windows_sys::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows_sys::Win32::Security::{
    ACE_HEADER, GetAce, GetKernelObjectSecurity, GetSecurityDescriptorSacl, INHERITED_ACE, LABEL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
    SetKernelObjectSecurity,
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GetFileInformationByHandle, READ_CONTROL, WRITE_OWNER,
};

use super::walk;

const PRIVATE: &str = "S:(ML;OICI;NRNWNX;;;ME)";
const PROGRAM: &str = "S:(ML;OICI;NW;;;ME)";
const PICKED: &str = "S:(ML;OICI;NWNX;;;ME)";
const WRITABLE: &str = "S:(ML;OICI;NW;;;LW)";

pub(super) fn protect(lane: &impl WriteProof, data: &Path) -> io::Result<()> {
    protect_with(lane, data, |_| {})
}

fn protect_with(lane: &impl WriteProof, data: &Path, mut labelled: impl FnMut(&Path)) -> io::Result<()> {
    let private = Label::new(PRIVATE)?;
    let root = live_directory(lane, data)?;
    // Pin the engine folders while giving picked a less restrictive label. They are not part of the live walk.
    let engine = data.join("engine");
    let parent = make_directory(lane, &engine)?;
    let installs = engine.join("gecko-program");
    let programs = make_directory(lane, &installs)?;
    let marker = installs.join(walk::COMPLETE);
    if !private.matches(&root, true)? {
        // If inheritance was lost, even a completed walk cannot account for files made since then.
        match fs::remove_file(lane, &marker) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        private.set(&root, true)?;
    }
    private.set(&parent, true)?;
    private.set(&programs, true)?;

    // Servo's fence sets low labels on profile and frames, but only changes the access list on picked.
    let web = engine.join("web");
    let _web = make_directory(lane, &web)?;
    let picked = Label::new(PICKED)?;
    for path in [engine.join("picked"), web.join("picked")] {
        picked.tree(lane, &path, &make_directory(lane, &path)?)?;
    }
    walk::once(lane, &marker, || {
        walk::children(lane, data, |path, folder| {
            let file = retry(lane, || {
                let file = opened(lane, path, folder, Access::Live)?;
                if let Some(file) = &file {
                    private.set(file, folder)?;
                }
                Ok(file)
            })?;
            if file.is_some() {
                labelled(path);
            }
            Ok(file)
        })
    })
}

fn retry<T>(lane: &impl WriteProof, mut work: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for _ in 0..10 {
        match work() {
            Err(error) if matches!(error.raw_os_error().map(|code| code as u32), Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)) => {
                fs::sleep(lane, std::time::Duration::from_millis(50));
            }
            result => return result,
        }
    }
    work()
}

fn live_directory(lane: &impl WriteProof, path: &Path) -> io::Result<File> {
    retry(lane, || opened(lane, path, true, Access::Live))?.ok_or_else(|| io::Error::other("a data folder is a reparse point"))
}

/// The version folder alone, not the downloads and staging folders beside it. The scripts installed there later inherit its label.
pub(super) fn prepare(lane: &impl WriteProof, engine: &Path, program: &Path) -> io::Result<()> {
    let engine = std::path::absolute(engine)?;
    let installs = engine.join("gecko-program");
    if program.parent() != Some(installs.as_path()) || program.file_name().is_none() {
        return Err(io::Error::other("Gecko is not in its installation folder"));
    }
    let data = directory(lane, engine.parent().ok_or_else(|| io::Error::other("missing data folder"))?)?;
    let private = Label::new(PRIVATE)?;
    if !private.matches(&data, true)? {
        return Err(io::Error::other("the data folder has lost its mandatory label"));
    }
    let _engine = directory(lane, &engine)?;
    let _installs = directory(lane, &installs)?;
    Label::new(PROGRAM)?.tree(lane, program, &directory(lane, program)?)?;

    let gecko = engine.join("gecko");
    let parent = make_directory(lane, &gecko)?;
    private.set(&parent, true)?;
    let picked = gecko.join("picked");
    Label::new(PICKED)?.tree(lane, &picked, &make_directory(lane, &picked)?)?;
    // coy-gecko replaces gecko-frames and the fence labels it again. The host's separate channel, frames, stays outside the child's fence.
    let writable = Label::new(WRITABLE)?;
    for path in [gecko.join("profile"), gecko.join("gecko-frames")] {
        writable.tree(lane, &path, &make_directory(lane, &path)?)?;
    }
    Ok(())
}

fn make_directory(lane: &impl WriteProof, path: &Path) -> io::Result<File> {
    match fs::create_dir(lane, path) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(error),
        _ => directory(lane, path),
    }
}

fn directory(lane: &impl WriteProof, path: &Path) -> io::Result<File> {
    opened(lane, path, true, Access::Strict)?.ok_or_else(|| io::Error::other("an engine folder is a reparse point"))
}

enum Access {
    Live,
    Strict,
    Relaxing,
}

/// Only the walk over Coy's own files shares deletion. A less restrictive label must never reach another name.
fn opened(lane: &impl WriteProof, path: &Path, directory: bool, access: Access) -> io::Result<Option<File>> {
    let mut options = fs::OpenOptions::new();
    options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
    options.access_mode(READ_CONTROL | WRITE_OWNER | FILE_READ_ATTRIBUTES | if directory { FILE_LIST_DIRECTORY } else { 0 });
    options.share_mode(match access {
        Access::Live => FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        _ if directory => FILE_SHARE_READ,
        _ => FILE_SHARE_READ | FILE_SHARE_WRITE,
    });
    let file = options.open(lane, path)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open and the output is a writable instance of the requested structure.
    worked(unsafe { GetFileInformationByHandle(file.as_raw_handle(), &raw mut info) })?;
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Ok(None);
    }
    if (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) != directory {
        return Err(io::Error::other("a file changed kind while setting its label"));
    }
    if matches!(access, Access::Relaxing) && !directory && info.nNumberOfLinks != 1 {
        return Err(io::Error::other("an engine file has another name"));
    }
    Ok(Some(file))
}

fn worked(answer: i32) -> io::Result<()> {
    if answer == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

struct Label {
    descriptor: PSECURITY_DESCRIPTOR,
}

impl Drop for Label {
    fn drop(&mut self) {
        // SAFETY: the descriptor came from the SDDL converter and is owned by this label alone.
        unsafe { LocalFree(self.descriptor) };
    }
}

impl Label {
    fn new(text: &str) -> io::Result<Self> {
        let wide: Vec<_> = text.encode_utf16().chain([0]).collect();
        let mut descriptor = null_mut();
        // SAFETY: the string is terminated and the output pointer lives through the call.
        worked(unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(wide.as_ptr(), SDDL_REVISION_1, &raw mut descriptor, null_mut()) })?;
        Ok(Self { descriptor })
    }

    fn tree(&self, lane: &impl WriteProof, path: &Path, root: &File) -> io::Result<()> {
        if self.matches(root, true)? {
            return Ok(());
        }
        // Keep the stack on the heap: the engine can leave a very deep tree behind.
        let mut stack = vec![(None, fs::read_dir(lane, path)?)];
        while let Some((_, entries)) = stack.last_mut() {
            let Some(entry) = entries.next() else {
                stack.pop();
                continue;
            };
            let entry = entry?;
            let folder = entry.metadata(lane)?.is_dir();
            let path = entry.path();
            let Some(file) = opened(lane, &path, folder, Access::Relaxing)? else {
                return Err(io::Error::other("an engine file is a reparse point"));
            };
            self.set(&file, folder)?;
            if folder {
                stack.push((Some(file), fs::read_dir(lane, path)?));
            }
        }
        self.set(root, true)
    }

    fn set(&self, file: &File, folder: bool) -> io::Result<()> {
        // SAFETY: both the handle and descriptor are live. Unlike SetSecurityInfo this sets only the object held open here.
        worked(unsafe { SetKernelObjectSecurity(file.as_raw_handle(), LABEL_SECURITY_INFORMATION, self.descriptor) })?;
        if !self.matches(file, folder)? {
            return Err(io::Error::other("the file system did not keep the mandatory label"));
        }
        Ok(())
    }

    fn matches(&self, file: &File, folder: bool) -> io::Result<bool> {
        // A descriptor containing only the mandatory label has one entry and one integrity SID. Fail closed if it does not fit.
        let mut room = [0u64; 32];
        let mut needed = 0;
        let found = room.as_mut_ptr().cast();
        // SAFETY: the buffer is aligned, its byte count is exact, and the handle is open for READ_CONTROL.
        worked(unsafe { GetKernelObjectSecurity(file.as_raw_handle(), LABEL_SECURITY_INFORMATION, found, size_of_val(&room) as u32, &raw mut needed) })?;
        // SAFETY: both descriptors are valid and remain alive while their entries are compared.
        unsafe {
            let Some(actual) = entry(found)? else { return Ok(false) };
            let expected = entry(self.descriptor)?.ok_or_else(|| io::Error::other("missing mandatory label"))?;
            // The system can mark an inherited entry and strips inheritance flags from files.
            let flags = actual[1] & !(INHERITED_ACE as u8);
            Ok((flags == expected[1] || (!folder && flags == 0)) && actual[0] == expected[0] && actual[2..] == expected[2..])
        }
    }
}

/// Safety: the descriptor must remain valid for the lifetime of the returned entry.
unsafe fn entry<'a>(descriptor: PSECURITY_DESCRIPTOR) -> io::Result<Option<&'a [u8]>> {
    let (mut present, mut list, mut defaulted, mut ace) = (0, null_mut(), 0, null_mut());
    // SAFETY: the caller holds the descriptor. Windows supplies the list and the size of each entry within it.
    unsafe {
        worked(GetSecurityDescriptorSacl(descriptor, &raw mut present, &raw mut list, &raw mut defaulted))?;
        if present == 0 || list.is_null() || (*list).AceCount != 1 {
            return Ok(None);
        }
        worked(GetAce(list, 0, &raw mut ace))?;
        let size = (*ace.cast::<ACE_HEADER>()).AceSize;
        Ok(Some(std::slice::from_raw_parts(ace.cast(), size.into())))
    }
}

#[cfg(test)]
mod tests;
