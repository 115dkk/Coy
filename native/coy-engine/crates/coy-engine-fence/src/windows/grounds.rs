//! What the engine may open on Windows beside what every user of the computer may.
//!
//! Its token shuts the person's own name out, so a folder is opened by the name of the person's session at the computer. Who else has that name?
//! Every program of the person's in this session, which may open the folder anyway. And the processes that other browsers keep behind a fence of
//! their own: they are denied, by the mark that their tokens have and this one's has not. Another person who is signed in at the same time has
//! another session. After the next sign-in the name is a new one, and the folders are given it at the next start.
use std::fs;
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Security::Authorization::{
    EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW, NO_MULTIPLE_TRUSTEE, SE_FILE_OBJECT, SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_GROUP,
    TRUSTEE_IS_SID, TRUSTEE_W,
};
use windows_sys::Win32::Security::{
    ACE_HEADER, ACL, AclSizeInformation, DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetAclInformation, NO_INHERITANCE, PSECURITY_DESCRIPTOR, PSID,
    SUB_CONTAINERS_AND_OBJECTS_INHERIT,
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_EXECUTE,
    FILE_GENERIC_READ, FILE_GENERIC_WRITE, READ_CONTROL, WRITE_DAC, WRITE_OWNER,
};

use super::names::{Rights, Sid, USERS, wide, worked};
use super::token::Person;
use crate::Grounds;

/// Without the right to run what lies there.
const READ: u32 = FILE_GENERIC_READ;
const WRITE: u32 = FILE_GENERIC_READ | FILE_GENERIC_WRITE;

/// Gives the engine's folders their rights, and what is in them. Neither goes through a link: an engine that was taken over could have put one there
/// that leads to the person's own files, and this runs with all that the person may.
pub fn open(own: &Grounds, person: &Person) -> io::Result<()> {
    // No one but the person, the system and the administrators, for a start.
    let ours = format!("(D;OICI;FA;;;RC)(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{})", person.name);
    let session = &person.session;
    let reads = format!("D:P{ours}(A;OICI;{READ:#x};;;{session})");
    // The folder itself stays where it is. What is in it may be deleted, and is at the low level, where the engine may write.
    let writes = format!("D:P{ours}(A;;{WRITE:#x};;;{session})(A;OICIIO;{:#x};;;{session})S:(ML;OICI;NW;;;LW)", WRITE | DELETE);
    let within = format!("D:{ours}(A;OICI;{:#x};;;{session})S:(ML;OICI;NW;;;LW)", WRITE | DELETE);
    for (folders, top, within) in [(&own.read, &reads, &reads), (&own.write, &writes, &within), (&own.share, &writes, &within)] {
        let (top, within) = (Rights::parse(top)?, Rights::parse(within)?);
        for folder in folders {
            give(folder, &top, &within).map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", folder.display())))?;
        }
    }
    Ok(())
}

/// Rights that only the person has, for the file that the engine must not be able to read and for its folder. Coy's own may be one that everybody
/// reads, as on a second disk.
pub fn close(file: &Path, person: &Person) -> io::Result<()> {
    let ours = Rights::parse(&format!("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{})", person.name))?;
    file.ancestors().take(2).try_for_each(|path| ours.set(opened(path)?.as_raw_handle()))
}

fn opened(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.access_mode(READ_CONTROL | WRITE_DAC | WRITE_OWNER).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
    options.open(path)
}

fn give(folder: &Path, top: &Rights, within: &Rights) -> io::Result<()> {
    let handle = opened(folder)?;
    let attributes = fs::symlink_metadata(folder)?.file_attributes();
    if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 || attributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
        return Err(io::Error::other("it is no folder but leads to another one"));
    }
    // Set last, so that a start that was cut short is made up for by the next one.
    if top.are_those_of(handle.as_raw_handle())? {
        return Ok(());
    }
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            // Of the entry itself, wherever it leads.
            let attributes = entry.metadata()?.file_attributes();
            if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                continue;
            }
            within.set(opened(&entry.path())?.as_raw_handle())?;
            if attributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
                folders.push(entry.path());
            }
        }
    }
    top.set(handle.as_raw_handle())
}

/// The program itself, the libraries beside it, and the fonts that the person has installed for themselves alone, which many in Korea have. They may
/// lie in the person's own folder. Every user of the computer may read them from now on: there is no secret in them, and what every user may read is
/// open to the engine.
///
/// It says nothing when that does not work, as in a folder of the administrators', where they are readable already. Whether they are is seen by
/// whether the engine starts and finds its fonts.
pub fn open_what_is_no_secret() {
    if let Ok(program) = std::env::current_exe() {
        let beside = program.parent().and_then(|folder| fs::read_dir(folder).ok()).into_iter().flatten().flatten().map(|entry| entry.path());
        let libraries = beside.filter(|path| path.extension().is_some_and(|end| end.eq_ignore_ascii_case("dll")));
        // Each by itself and not the folder, in which who knows what may lie.
        for file in libraries.chain([program.clone()]) {
            let _ = let_users_read(&file, NO_INHERITANCE);
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let fonts = PathBuf::from(local).join(r"Microsoft\Windows\Fonts");
        if fonts.is_dir() {
            let _ = let_users_read(&fonts, SUB_CONTAINERS_AND_OBJECTS_INHERIT);
        }
    }
}

/// Adds an entry to those that are there, and to all within a folder. Nothing that an engine can write to is opened so.
fn let_users_read(path: &Path, inheritance: u32) -> io::Result<()> {
    let (path, users) = (wide(path.as_os_str()), Sid::parse(USERS)?);
    let (mut list, mut rights): (*mut ACL, PSECURITY_DESCRIPTOR) = (std::ptr::null_mut(), std::ptr::null_mut());
    let none = std::ptr::null_mut;
    // SAFETY: the path ends with a zero, and the two places that are wanted are there for the length of the call.
    let told = unsafe {
        GetNamedSecurityInfoW(path.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, none(), none(), &raw mut list, std::ptr::null_mut(), &raw mut rights)
    };
    if told != 0 {
        return Err(io::Error::from_raw_os_error(told as i32));
    }
    let _rights = Freed(rights);
    // Without a list everybody may do everything.
    // SAFETY: the list lies in the rights, which are there until the end.
    if list.is_null() || unsafe { names(list, users.as_ptr()) } {
        return Ok(());
    }
    let entry = EXPLICIT_ACCESS_W {
        grfAccessPermissions: FILE_GENERIC_READ | FILE_GENERIC_EXECUTE,
        grfAccessMode: GRANT_ACCESS,
        grfInheritance: inheritance,
        Trustee: TRUSTEE_W {
            pMultipleTrustee: std::ptr::null_mut(),
            MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_GROUP,
            ptstrName: users.as_ptr().cast(),
        },
    };
    let mut longer = std::ptr::null_mut();
    // SAFETY: there is one entry, whose name outlives the call, as does the old list.
    let made = unsafe { SetEntriesInAclW(1, &raw const entry, list, &raw mut longer) };
    if made != 0 {
        return Err(io::Error::from_raw_os_error(made as i32));
    }
    let _longer = Freed(longer.cast());
    // SAFETY: the path ends with a zero, and the list was made just now. The parts that are not named stay as they are.
    let set = unsafe {
        SetNamedSecurityInfoW(path.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, std::ptr::null_mut(), std::ptr::null_mut(), longer, std::ptr::null())
    };
    if set == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(set as i32)) }
}

/// Whether an entry of the list lets this name in, or denies it: somebody has thought of it either way. Safety: `list` is a list.
unsafe fn names(list: *const ACL, name: PSID) -> bool {
    /// The entries that let in and that deny, which begin alike: a header, the rights and the name.
    const KNOWN: [u8; 2] = [0, 1];
    let mut size = windows_sys::Win32::Security::ACL_SIZE_INFORMATION::default();
    // SAFETY: the caller vouches for the list, and the structure is the one that the call fills in.
    if worked(unsafe { GetAclInformation(list, (&raw mut size).cast(), size_of_val(&size) as u32, AclSizeInformation) }).is_err() {
        return false;
    }
    (0..size.AceCount).any(|at| {
        let mut entry = std::ptr::null_mut();
        // SAFETY: the list has that many entries. One of the known kinds has its name behind eight bytes.
        unsafe {
            GetAce(list, at, &raw mut entry) != 0
                && KNOWN.contains(&(*entry.cast::<ACE_HEADER>()).AceType)
                && EqualSid(entry.cast::<u8>().add(8).cast(), name) != 0
        }
    })
}

struct Freed(*mut std::ffi::c_void);

impl Drop for Freed {
    fn drop(&mut self) {
        // SAFETY: the system gave it with a call that says to free it so, and nothing has.
        unsafe { windows_sys::Win32::Foundation::LocalFree(self.0) };
    }
}
