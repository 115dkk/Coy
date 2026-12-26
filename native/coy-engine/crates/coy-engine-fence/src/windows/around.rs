//! Another program behind the fence, or behind its low level alone, to find out what that program needs (`examples/around.rs`). It says nothing of
//! itself, so nobody waits for it to arrive: its first thread keeps the rights of the start until it gives them up (`RevertToSelf`).
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::null;

use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, DETACHED_PROCESS, EXTENDED_STARTUPINFO_PRESENT, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    SetThreadToken,
};

use super::grounds;
use super::names::{Rights, denies_the_other, wide, worked};
use super::start::{Attributes, MITIGATIONS, Place, Second, duplicate};
use super::token::{Person, new_name};
use crate::Grounds;

/// How much of the fence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// The engine's own token.
    Fence,
    /// The same, but what it makes is not shut to the processes that a program keeps behind a fence of its own (the mark `RESTRICTED`).
    Unmarked,
    /// The same, but the person's own name counts, in both of the system's looks. So it reads what the person may.
    Named,
    /// The person's token at the low level, without groups that a program has no use for: it reads what the person may, and changes nothing but
    /// what is at that level.
    Low,
}

impl How {
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "fence" => Self::Fence,
            "unmarked" => Self::Unmarked,
            "named" => Self::Named,
            "low" => Self::Low,
            _ => return None,
        })
    }
}

/// Starts `program` and gives the code that it ends with.
pub fn around(own: &Grounds, how: How, program: &Path, arguments: &[OsString]) -> io::Result<i32> {
    let person = Person::of_this_process()?;
    grounds::open(own, &person)?;
    let name = new_name()?;
    let other = denies_the_other(own.kind, ";GA");
    let marked = if how == How::Unmarked { "" } else { "(D;;GA;;;RC)" };
    let rights = Rights::parse(&format!("D:{marked}{other}(A;;GA;;;SY)(A;;GA;;;{})(A;;GA;;;{})(A;;GA;;;{name})", person.name, person.session))?;
    let (kept, first) = match how {
        How::Fence | How::Unmarked | How::Named => {
            let tokens = person.tokens_for(own.kind, &name, &rights, how == How::Named)?;
            (tokens.kept, Some(tokens.first))
        }
        How::Low => (person.at_the_low_level()?, None),
    };
    let place = Place::new(&person, own.kind)?;
    // SAFETY: a job without a name and with the rights of this process's own things.
    let job = unsafe { CreateJobObjectW(null(), null()) };
    if job.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: it was made just now, and nobody else has it.
    let job = unsafe { OwnedHandle::from_raw_handle(job) };
    // It may start others, and all of them end with this process. The limits for windows stay away: a job within this one could not have its own.
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: the structure belongs to the question, and the call only reads it.
    worked(unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    })?;

    let streams = [
        duplicate(windows_sys::Win32::System::Console::STD_INPUT_HANDLE)?,
        duplicate(windows_sys::Win32::System::Console::STD_OUTPUT_HANDLE)?,
        duplicate(windows_sys::Win32::System::Console::STD_ERROR_HANDLE)?,
    ];
    let handles = streams.each_ref().map(|stream| stream.as_ref().map_or(std::ptr::null_mut(), AsRawHandle::as_raw_handle));
    let passed: Vec<_> = handles.into_iter().filter(|handle| !handle.is_null()).collect();
    let jobs = [job.as_raw_handle()];
    let mut attributes = Attributes::new(3)?;
    if !passed.is_empty() {
        attributes.add(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, passed.as_slice())?;
    }
    attributes.add(PROC_THREAD_ATTRIBUTE_JOB_LIST, jobs.as_slice())?;
    attributes.add(PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, std::slice::from_ref(&MITIGATIONS))?;

    let mut line = line_of(program, arguments);
    let folder = wide(&std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()));
    let mut desktop = wide(&place.name);
    let mut start = STARTUPINFOEXW::default();
    start.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    start.StartupInfo.lpDesktop = desktop.as_mut_ptr();
    start.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    [start.StartupInfo.hStdInput, start.StartupInfo.hStdOutput, start.StartupInfo.hStdError] = handles;
    start.lpAttributeList = attributes.list();
    let flags = CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT | DETACHED_PROCESS;
    let (own_things, mut started) = (rights.attributes(), PROCESS_INFORMATION::default());
    // SAFETY: every text ends with a zero, and the line may be written to. The attributes, and all that they point to, live until the end of this
    // function. No variables given means those of this process.
    worked(unsafe {
        CreateProcessAsUserW(
            kept.as_raw_handle(),
            wide(program.as_os_str()).as_ptr(),
            line.as_mut_ptr(),
            &raw const own_things,
            &raw const own_things,
            1,
            flags,
            null(),
            folder.as_ptr(),
            (&raw const start).cast(),
            &raw mut started,
        )
    })?;
    // SAFETY: the call has just given both, and nobody else has them.
    let (process, thread) = unsafe { (OwnedHandle::from_raw_handle(started.hProcess), OwnedHandle::from_raw_handle(started.hThread)) };
    if let Some(first) = &first {
        let of = thread.as_raw_handle();
        // SAFETY: the thread and the token are open, and the thread has not run yet.
        worked(unsafe { SetThreadToken(&raw const of, first.as_raw_handle()) })?;
    }
    // SAFETY: the thread is open.
    if unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX {
        return Err(io::Error::last_os_error());
    }
    Second::new(process, job, place).wait()
}

/// The line of a program's arguments, each in quotation marks. None of them has one in it, and none ends with a backslash: they are paths and names.
fn line_of(program: &Path, arguments: &[OsString]) -> Vec<u16> {
    let mut line = OsString::new();
    for one in [program.as_os_str()].into_iter().chain(arguments.iter().map(OsString::as_os_str)) {
        let quoted: [&OsStr; 3] = ["\"".as_ref(), one, "\" ".as_ref()];
        quoted.into_iter().for_each(|part| line.push(part));
    }
    wide(&line)
}

/// What holds a process, in a line for a log: its level, whether its token has a list of names that alone count, and whether it is in a job.
pub fn held(process: u32) -> io::Result<String> {
    use windows_sys::Win32::System::JobObjects::IsProcessInJob;
    use windows_sys::Win32::System::Threading::{OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION};
    let mut token = std::ptr::null_mut();
    let mut in_job = 0;
    // SAFETY: the process and its token are opened here, and every place for an answer is there for the length of its call.
    let token = unsafe {
        let open = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
        if open.is_null() {
            return Err(io::Error::last_os_error());
        }
        let open = OwnedHandle::from_raw_handle(open);
        worked(OpenProcessToken(open.as_raw_handle(), windows_sys::Win32::Security::TOKEN_QUERY, &raw mut token))?;
        worked(IsProcessInJob(open.as_raw_handle(), std::ptr::null_mut(), &raw mut in_job))?;
        OwnedHandle::from_raw_handle(token)
    };
    let (level, restricted) = super::token::seen(&token)?;
    Ok(format!("level {level:#x}, restricted {restricted}, in a job {}", in_job != 0))
}
