//! What a process may do on Windows is in its token: who it is, which groups it is in, and at which level it runs. The person's own token is read
//! here, and two with less are made from it.
//!
//! The one that the engine keeps is what Chromium calls `USER_LIMITED`. The system checks each access twice with such a token: once with the names
//! that count, and once more with a short list of names alone (the restricting ones), and both have to be let in.
//!
//! - The person and the administrators count only where something is denied. So what belongs to the person is closed.
//! - What every user of the computer may read is open: the system's libraries and fonts.
//! - The name of this session at the computer counts in both. By it the engine opens its folders, its program and the person's own fonts, and what
//!   Direct3D shares within the session.
//! - The list has a name in it that was made up for this start. Whatever the process makes is open to that name, and no other process has it.
//! - It has the name of the kind of engine too, which the other engines deny.
//! - The mark `RESTRICTED` is left out, though the tokens of other browsers have it. What is denied to that mark is denied to their processes behind
//!   a fence, which would else have the names that open the engine's folders.
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
use windows_sys::Win32::Security::{
    CreateRestrictedToken, DISABLE_MAX_PRIVILEGE, DuplicateTokenEx, EqualSid, GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation,
    IsTokenRestricted, PSID, SID_AND_ATTRIBUTES, SecurityImpersonation, SetTokenInformation, TOKEN_ALL_ACCESS, TOKEN_DEFAULT_DACL, TOKEN_GROUPS,
    TOKEN_INFORMATION_CLASS, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TOKEN_USER, TokenDefaultDacl, TokenGroups, TokenImpersonation, TokenIntegrityLevel, TokenUser,
};
use windows_sys::Win32::System::SystemServices::{SE_GROUP_INTEGRITY, SE_GROUP_LOGON_ID};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use super::names::{EVERYBODY, INTERACTIVE, LOW, Rights, Sid, USERS, of_kind, worked, written};
use crate::Kind;

/// The token of this process, and who is in it.
pub struct Person {
    token: OwnedHandle,
    user: Vec<u64>,
    groups: Vec<u64>,
    /// Written.
    pub name: String,
    /// The name of the session at the computer, which is another after each sign-in.
    pub session: String,
}

/// The two tokens of a process behind the fence.
pub struct Tokens {
    /// What it is.
    pub kept: OwnedHandle,
    /// What its first thread has until it goes behind the fence, so that Windows can start the program at all. It opens what the person may, but
    /// changes nothing.
    pub first: OwnedHandle,
}

pub fn of_this_process(rights: u32) -> io::Result<OwnedHandle> {
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: the process is this one, and the place for the answer is there for the length of the call.
    worked(unsafe { OpenProcessToken(GetCurrentProcess(), rights, &raw mut token) })?;
    // SAFETY: it was opened just now, and nobody else has it.
    Ok(unsafe { OwnedHandle::from_raw_handle(token) })
}

/// What a token says of itself, in eights, as its parts have to lie.
fn told(token: &OwnedHandle, what: TOKEN_INFORMATION_CLASS) -> io::Result<Vec<u64>> {
    let mut needed = 0;
    // SAFETY: asked with no room, the call says how much there has to be.
    unsafe { GetTokenInformation(token.as_raw_handle(), what, std::ptr::null_mut(), 0, &raw mut needed) };
    let mut room = vec![0u64; (needed as usize).div_ceil(8).max(1)];
    // SAFETY: the room is at least as large as the call is told.
    worked(unsafe { GetTokenInformation(token.as_raw_handle(), what, room.as_mut_ptr().cast(), needed, &raw mut needed) })?;
    Ok(room)
}

fn set<T>(token: &OwnedHandle, what: TOKEN_INFORMATION_CLASS, to: &T) -> io::Result<()> {
    // SAFETY: the caller gives the structure that belongs to `what`, and the call only reads it.
    worked(unsafe { SetTokenInformation(token.as_raw_handle(), what, std::ptr::from_ref(to).cast(), size_of::<T>() as u32) })
}

/// Whether this process is one that was started with [`Tokens::kept`]: it asks the system, and believes nothing that it was told.
pub fn is_fenced() -> bool {
    let Ok(token) = of_this_process(TOKEN_QUERY) else { return false };
    // SAFETY: the token is open.
    let is_restricted = unsafe { IsTokenRestricted(token.as_raw_handle()) } != 0;
    is_restricted && level(&token).is_ok_and(|level| level <= 0x1000)
}

/// Its level, and whether it is restricted.
pub fn seen(token: &OwnedHandle) -> io::Result<(u32, bool)> {
    // SAFETY: the token is open.
    Ok((level(token)?, unsafe { IsTokenRestricted(token.as_raw_handle()) } != 0))
}

/// 0x1000 is low, 0x2000 what a person's programs have.
fn level(token: &OwnedHandle) -> io::Result<u32> {
    let told = told(token, TokenIntegrityLevel)?;
    // SAFETY: asked for the level, the system has put this structure there, whose name lies in the same room and has a part at the least.
    unsafe {
        let sid = (*told.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        Ok(*GetSidSubAuthority(sid, u32::from((*GetSidSubAuthorityCount(sid)).saturating_sub(1))))
    }
}

/// Sets the level of a token. To a higher one than it has only the system can.
pub fn set_level(token: &OwnedHandle, level: &str) -> io::Result<()> {
    let sid = Sid::parse(level)?;
    set(token, TokenIntegrityLevel, &TOKEN_MANDATORY_LABEL { Label: SID_AND_ATTRIBUTES { Sid: sid.as_ptr(), Attributes: SE_GROUP_INTEGRITY as u32 } })
}

/// A name that nobody has. `S-1-9` is where programs make up their own.
pub fn new_name() -> io::Result<String> {
    let mut parts = [0u32; 4];
    // SAFETY: the room is as long as the call is told, and no provider means the system's own.
    let status = unsafe { BCryptGenRandom(std::ptr::null_mut(), parts.as_mut_ptr().cast(), size_of_val(&parts) as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status != 0 {
        return Err(io::Error::other(format!("the system has no random numbers ({status:#x})")));
    }
    let [a, b, c, d] = parts;
    Ok(format!("S-1-9-{a}-{b}-{c}-{d}"))
}

impl Person {
    pub fn of_this_process() -> io::Result<Self> {
        let token = of_this_process(TOKEN_ALL_ACCESS)?;
        let (user, groups) = (told(&token, TokenUser)?, told(&token, TokenGroups)?);
        let mut person = Self { token, user, groups, name: String::new(), session: String::new() };
        // SAFETY: the names lie in the rooms that `person` holds.
        unsafe {
            person.name = written(person.user())?;
            let session = person.groups().into_iter().find(|group| group.Attributes & SE_GROUP_LOGON_ID as u32 == SE_GROUP_LOGON_ID as u32);
            person.session = written(session.ok_or_else(|| io::Error::other("this process belongs to no session at the computer"))?.Sid)?;
        }
        Ok(person)
    }

    fn user(&self) -> PSID {
        // SAFETY: asked for the user, the system has put this structure there.
        unsafe { (*self.user.as_ptr().cast::<TOKEN_USER>()).User.Sid }
    }

    /// All groups but the level, which the system has among them.
    fn groups(&self) -> Vec<SID_AND_ATTRIBUTES> {
        let groups = self.groups.as_ptr().cast::<TOKEN_GROUPS>();
        // SAFETY: asked for the groups, the system has put their number there and as many of them behind it.
        let all = unsafe { std::slice::from_raw_parts((&raw const (*groups).Groups).cast::<SID_AND_ATTRIBUTES>(), (*groups).GroupCount as usize) };
        all.iter().filter(|group| group.Attributes & SE_GROUP_INTEGRITY as u32 == 0).copied().collect()
    }

    fn less(&self, flags: u32, denied: &[PSID], list: &[PSID]) -> io::Result<OwnedHandle> {
        let entries = |names: &[PSID]| names.iter().map(|&sid| SID_AND_ATTRIBUTES { Sid: sid, Attributes: 0 }).collect::<Vec<_>>();
        let (denied, list, mut token) = (entries(denied), entries(list), std::ptr::null_mut());
        // SAFETY: both lists are as long as the call is told, the names in them outlive it, and no single right is named.
        worked(unsafe {
            CreateRestrictedToken(
                self.token.as_raw_handle(),
                flags,
                denied.len() as u32,
                denied.as_ptr(),
                0,
                null(),
                list.len() as u32,
                list.as_ptr(),
                &raw mut token,
            )
        })?;
        // SAFETY: it was made just now, and nobody else has it.
        Ok(unsafe { OwnedHandle::from_raw_handle(token) })
    }

    /// All that the person may by their own name, but at the low level, without special rights and without the administrators' and other groups.
    #[cfg(feature = "around")]
    pub fn at_the_low_level(&self) -> io::Result<OwnedHandle> {
        let open = [EVERYBODY, USERS, INTERACTIVE, &self.session].into_iter().map(Sid::parse).collect::<io::Result<Vec<_>>>()?;
        // SAFETY: all of them are names.
        let is_open = |sid: PSID| open.iter().any(|open| unsafe { EqualSid(sid, open.as_ptr()) } != 0);
        let denied: Vec<PSID> = self.groups().iter().map(|group| group.Sid).filter(|&sid| !is_open(sid)).collect();
        let token = self.less(DISABLE_MAX_PRIVILEGE, &denied, &[])?;
        set_level(&token, LOW)?;
        Ok(token)
    }

    /// The tokens for a process of which `own` are the rights to all that it makes, `kind` which engine it is, and `name` the name that was made up
    /// for it.
    pub fn tokens(&self, kind: Kind, name: &str, own: &Rights) -> io::Result<Tokens> {
        self.tokens_for(kind, name, own, false)
    }

    /// [`Self::tokens`]. `named`: the person's own name counts as well, for a trial (`around.rs`).
    pub(super) fn tokens_for(&self, kind: Kind, name: &str, own: &Rights, named: bool) -> io::Result<Tokens> {
        let groups = self.groups();
        let everything: Vec<PSID> = groups.iter().map(|group| group.Sid).chain([self.user()]).collect();
        let person = named.then_some(self.name.as_str());
        let open = [EVERYBODY, USERS, INTERACTIVE, &self.session].into_iter().chain(person).map(Sid::parse).collect::<io::Result<Vec<_>>>()?;
        // SAFETY: all of them are names.
        let is_open = |sid: PSID| open.iter().any(|open| unsafe { EqualSid(sid, open.as_ptr()) } != 0);
        let denied: Vec<PSID> = everything.iter().copied().filter(|&sid| !is_open(sid)).collect();
        let (name, kind) = (Sid::parse(name)?, Sid::parse(of_kind(kind))?);
        let list: Vec<PSID> = open.iter().map(Sid::as_ptr).chain([name.as_ptr(), kind.as_ptr()]).collect();
        // Of all special rights it keeps the one to go through folders that it may not list, which every program has.
        let kept = self.less(DISABLE_MAX_PRIVILEGE, &denied, &list)?;
        // Windows takes this one for a thread of the other only if it has a list too, and here everything is on it.
        // The first thread must be shut out of the other engines even before it gives up this token.
        let mut first_names = everything;
        first_names.push(kind.as_ptr());
        let first = self.less(0, &[], &first_names)?;
        for token in [&kept, &first] {
            set(token, TokenDefaultDacl, &TOKEN_DEFAULT_DACL { DefaultDacl: own.list()? })?;
            set_level(token, LOW)?;
        }
        let mut thread = std::ptr::null_mut();
        // SAFETY: the token is open, no rights to the new one are named, and the place for the answer is there for the length of the call.
        worked(unsafe { DuplicateTokenEx(first.as_raw_handle(), TOKEN_ALL_ACCESS, null(), SecurityImpersonation, TokenImpersonation, &raw mut thread) })?;
        // SAFETY: it was made just now, and nobody else has it.
        Ok(Tokens { kept, first: unsafe { OwnedHandle::from_raw_handle(thread) } })
    }
}
