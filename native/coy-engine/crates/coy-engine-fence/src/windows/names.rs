//! Who may do what to a file, a process or a desktop, in the system's own short form of it (SDDL), and the names (SIDs) that stand in it.
use std::ffi::{OsStr, c_void};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, ConvertStringSidToSidW,
    SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, GetKernelObjectSecurity, GetSecurityDescriptorControl, GetSecurityDescriptorDacl, InitializeSecurityDescriptor,
    LABEL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SE_DACL_AUTO_INHERIT_REQ, SE_DACL_AUTO_INHERITED, SE_DACL_PROTECTED, SECURITY_ATTRIBUTES,
    SECURITY_DESCRIPTOR, SetKernelObjectSecurity, SetSecurityDescriptorControl, SetSecurityDescriptorDacl,
};
use windows_sys::Win32::System::SystemServices::SECURITY_DESCRIPTOR_REVISION;

use crate::Kind;

/// Everybody, the users of this computer, those who sit at it, the administrators, and the mark that every token has which other browsers give to
/// their own processes behind a fence.
pub const EVERYBODY: &str = "S-1-1-0";
pub const USERS: &str = "S-1-5-32-545";
pub const INTERACTIVE: &str = "S-1-5-4";

/// The name of a kind of engine, the same at every start. It is in the list of that engine's token and opens nothing: the other engines deny it.
/// `S-1-9` is where programs make up their own, and the three numbers behind it are the letters of "Coy". One that is made up
/// for a start has four numbers that nobody can guess (`token.rs`).
pub fn of_kind(kind: Kind) -> &'static str {
    match kind {
        Kind::Here => "S-1-9-67-111-121-1",
        Kind::Web => "S-1-9-67-111-121-2",
        Kind::Gecko => "S-1-9-67-111-121-3",
    }
}

/// Deny both other engines before allowing anyone: for a folder and all that is in it
/// (`"OICI;FA"`), or for a thing of another kind (`";GA"`).
pub fn denies_the_others(kind: Kind, everything: &str) -> String {
    [Kind::Here, Kind::Web, Kind::Gecko].into_iter().filter(|&other| other != kind).map(|other| format!("(D;{everything};;;{})", of_kind(other))).collect()
}

/// The level at which a process can change nothing that has none.
pub const LOW: &str = "S-1-16-4096";

pub fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// What the system says of a call that answers whether it worked.
pub fn worked(answer: i32) -> io::Result<()> {
    if answer == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// Memory that the system has given and takes back.
struct Given(*mut c_void);

impl Drop for Given {
    fn drop(&mut self) {
        // SAFETY: the system gave it with a call that says to free it so, and nothing has.
        unsafe { LocalFree(self.0) };
    }
}

pub struct Sid(Given);

impl Sid {
    pub fn parse(text: &str) -> io::Result<Self> {
        let mut sid: PSID = null_mut();
        // SAFETY: the text ends with a zero, and the place for the answer is there for the length of the call.
        worked(unsafe { ConvertStringSidToSidW(wide(text.as_ref()).as_ptr(), &raw mut sid) })?;
        Ok(Self(Given(sid)))
    }

    pub fn as_ptr(&self) -> PSID {
        self.0.0
    }
}

/// The name in its written form. Safety: `sid` points to one.
pub unsafe fn written(sid: PSID) -> io::Result<String> {
    let mut text = null_mut();
    // SAFETY: the caller vouches for the name, and the place for the answer is there for the length of the call.
    worked(unsafe { ConvertSidToStringSidW(sid, &raw mut text) })?;
    // SAFETY: the call has given a text that ends with a zero.
    Ok(unsafe { taken(text) })
}

/// Safety: `text` was given by the system, to be freed by its `LocalFree`, and ends with a zero.
unsafe fn taken(text: *mut u16) -> String {
    let given = Given(text.cast());
    // SAFETY: as the caller says; every step up to the zero is within the text.
    let length = (0..).take_while(|&at| unsafe { *text.add(at) } != 0).count();
    // SAFETY: the same letters, which are there until `given` goes.
    let text = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, length) });
    drop(given);
    text
}

/// Rights that were read from their written form.
pub struct Rights {
    given: Given,
    /// The parts that they have: the list, and a level or none.
    parts: u32,
}

impl Rights {
    pub fn parse(text: &str) -> io::Result<Self> {
        let mut rights: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: the text ends with a zero, the place for the answer is there for the length of the call, and its size is not wanted.
        worked(unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(wide(text.as_ref()).as_ptr(), SDDL_REVISION_1, &raw mut rights, null_mut()) })?;
        let level = if text.contains("(ML;") { LABEL_SECURITY_INFORMATION } else { 0 };
        Ok(Self { given: Given(rights), parts: DACL_SECURITY_INFORMATION | level })
    }

    /// For a thing that is about to be made. It holds as long as these rights do.
    pub fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: self.given.0, bInheritHandle: 0 }
    }

    /// The list of who may do what, without the level.
    pub fn list(&self) -> io::Result<*mut ACL> {
        let (mut there, mut by_default, mut list) = (0, 0, null_mut());
        // SAFETY: these are rights, and the three places are there for the length of the call.
        worked(unsafe { GetSecurityDescriptorDacl(self.given.0, &raw mut there, &raw mut list, &raw mut by_default) })?;
        if there == 0 || list.is_null() { Err(io::Error::other("the rights have no list")) } else { Ok(list) }
    }

    /// Gives a thing that is open exactly these rights, and nothing that lies within it.
    pub fn set(&self, thing: HANDLE) -> io::Result<()> {
        // SAFETY: these are rights, and the call only reads them. A handle that is none is an error.
        worked(unsafe { SetKernelObjectSecurity(thing, self.parts, self.given.0) })
    }

    fn written(rights: PSECURITY_DESCRIPTOR, what: u32) -> io::Result<String> {
        let mut text = null_mut();
        // SAFETY: the rights are ones that the system has made, and the place for the answer is there for the length of the call.
        worked(unsafe { ConvertSecurityDescriptorToStringSecurityDescriptorW(rights, SDDL_REVISION_1, what, &raw mut text, null_mut()) })?;
        // SAFETY: the call has given a text that ends with a zero.
        Ok(unsafe { taken(text) })
    }

    /// Whether a thing that is open has these rights already.
    pub fn are_those_of(&self, thing: HANDLE) -> io::Result<bool> {
        let mut room = held(thing, self.parts)?;
        Ok(entries(&Self::written(room.as_mut_ptr().cast(), self.parts)?) == entries(&Self::written(self.given.0, self.parts)?))
    }
}

/// The rights of a thing that is open, in eights, as they have to lie.
fn held(thing: HANDLE, what: u32) -> io::Result<Vec<u64>> {
    let mut needed = 0;
    // SAFETY: asked with no room, the call says how much there has to be.
    unsafe { GetKernelObjectSecurity(thing, what, null_mut(), 0, &raw mut needed) };
    let mut room = vec![0u64; (needed as usize).div_ceil(8)];
    // SAFETY: the room is as large as the call has said.
    worked(unsafe { GetKernelObjectSecurity(thing, what, room.as_mut_ptr().cast(), needed, &raw mut needed) })?;
    Ok(room)
}

/// The list of who may do what to a thing, as it is there.
pub struct List {
    /// As `entries.rs` reads it.
    pub bytes: Vec<u8>,
    /// Whether what its folder hands down reaches it, and other things of the kind that are to stay as they are.
    control: u16,
}

impl List {
    /// None for a thing that has no list, with which everybody may do everything.
    pub fn of(thing: HANDLE) -> io::Result<Option<Self>> {
        let mut room = held(thing, DACL_SECURITY_INFORMATION)?;
        let rights: PSECURITY_DESCRIPTOR = room.as_mut_ptr().cast();
        let (mut there, mut by_default, mut list, mut control, mut version) = (0, 0, null_mut::<ACL>(), 0, 0);
        // SAFETY: the system has put rights there, and every place for an answer is there for the length of its call.
        unsafe {
            worked(GetSecurityDescriptorDacl(rights, &raw mut there, &raw mut list, &raw mut by_default))?;
            worked(GetSecurityDescriptorControl(rights, &raw mut control, &raw mut version))?;
        }
        if there == 0 || list.is_null() {
            return Ok(None);
        }
        // SAFETY: a list says how long it is, and all of it lies in the room.
        let bytes = unsafe { std::slice::from_raw_parts(list.cast::<u8>(), (*list).AclSize.into()) }.to_vec();
        Ok(Some(Self { bytes, control }))
    }

    /// Whether the entries that its folder has handed down to it are marked so. They are not where the folder does not take part in handing down
    /// (it has a mark for that too), and a thing that is shut to what is handed down has none.
    pub fn marks_what_is_handed_down(&self) -> bool {
        self.control & (SE_DACL_AUTO_INHERITED | SE_DACL_PROTECTED) == SE_DACL_AUTO_INHERITED
    }

    /// Gives it to the thing, and to nothing that lies within it.
    pub fn set(&self, thing: HANDLE) -> io::Result<()> {
        // In fours, as a list has to lie.
        let mut list: Vec<u32> = self.bytes.chunks(4).map(|four| u32::from_le_bytes(std::array::from_fn(|at| four.get(at).copied().unwrap_or(0)))).collect();
        // The mark that a thing takes part in handing down is dropped by the system unless it is asked for with a second one.
        let asked = if self.control & SE_DACL_AUTO_INHERITED != 0 { SE_DACL_AUTO_INHERIT_REQ } else { 0 };
        let control = self.control & (SE_DACL_AUTO_INHERITED | SE_DACL_PROTECTED) | asked;
        let mut rights = SECURITY_DESCRIPTOR::default();
        let about: PSECURITY_DESCRIPTOR = (&raw mut rights).cast();
        // SAFETY: the rights are made in a place of their kind and point to the list, and both are there until the last call has read them.
        unsafe {
            worked(InitializeSecurityDescriptor(about, SECURITY_DESCRIPTOR_REVISION))?;
            worked(SetSecurityDescriptorDacl(about, 1, list.as_mut_ptr().cast(), 0))?;
            worked(SetSecurityDescriptorControl(about, SE_DACL_AUTO_INHERIT_REQ | SE_DACL_AUTO_INHERITED | SE_DACL_PROTECTED, control))?;
            worked(SetKernelObjectSecurity(thing, DACL_SECURITY_INFORMATION, about))
        }
    }
}

/// The list of a thing that is open, in its written form.
#[cfg(test)]
pub fn written_of(thing: HANDLE) -> io::Result<String> {
    Rights::written(held(thing, DACL_SECURITY_INFORMATION)?.as_mut_ptr().cast(), DACL_SECURITY_INFORMATION)
}

/// The entries alone. What stands before them says how they came about.
fn entries(rights: &str) -> Vec<&str> {
    rights.split_inclusive(')').filter_map(|part| part.find('(').map(|at| &part[at..])).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rights_are_the_same_by_their_entries() {
        let one = "D:P(A;OICI;FA;;;SY)(D;;GA;;;RC)S:(ML;;NW;;;LW)";
        assert_eq!(entries(one), ["(A;OICI;FA;;;SY)", "(D;;GA;;;RC)", "(ML;;NW;;;LW)"]);
        assert_eq!(entries(one), entries(&one.replace("D:P", "D:PAI")));
        assert_ne!(entries(one), entries("D:P(A;OICI;FA;;;SY)S:(ML;;NW;;;LW)"));
    }

    #[test]
    fn each_kind_of_engine_is_denied_by_what_is_the_others() {
        let [here, web, gecko] = [Kind::Here, Kind::Web, Kind::Gecko].map(of_kind);
        assert!(here != web && here != gecko && web != gecko);
        for (kind, a, b) in [(Kind::Here, web, gecko), (Kind::Web, here, gecko), (Kind::Gecko, here, web)] {
            for all in ["OICI;FA", ";GA"] {
                let text = format!("D:P{}(A;OICI;FA;;;SY)", denies_the_others(kind, all));
                let rights = Rights::parse(&text).unwrap();
                // As the system gives it back: that is how a folder is known to have its rights already.
                let written = Rights::written(rights.given.0, rights.parts).unwrap();
                assert_eq!(entries(&written), [format!("(D;{all};;;{a})"), format!("(D;{all};;;{b})"), "(A;OICI;FA;;;SY)".into()]);
            }
        }
    }

    #[test]
    fn names_and_rights_are_read_and_written() {
        let sid = Sid::parse(USERS).unwrap();
        // SAFETY: it was read just now.
        assert_eq!(unsafe { written(sid.as_ptr()) }.unwrap(), USERS);
        assert!(Sid::parse("nobody").is_err() && Rights::parse("(").is_err());
        let rights = Rights::parse("D:P(A;;GA;;;SY)S:(ML;;NW;;;LW)").unwrap();
        assert!(rights.list().is_ok());
        assert_eq!(entries(&Rights::written(rights.given.0, rights.parts).unwrap()), ["(A;;GA;;;SY)", "(ML;;NW;;;LW)"]);
    }
}
