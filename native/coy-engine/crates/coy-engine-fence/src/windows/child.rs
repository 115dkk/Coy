//! A child that starts processes of its own (ADR 0040). It keeps the rights of its first thread until its scripts call RevertToSelf.
use std::ffi::{OsStr, OsString};
use std::io::{self, PipeReader};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::process::Command;
use std::ptr::null;
use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::WaitForSingleObject;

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
use super::start::{Attributes, MITIGATIONS, Place};
use super::token::{Person, new_name};
use crate::Grounds;

/// Dropping the job ends the child and all that it has started.
pub struct Child {
    process: OwnedHandle,
    _job: OwnedHandle,
    _place: Place,
}

impl Child {
    pub fn ended(&self) -> bool {
        // SAFETY: the child handle is held until this call returns.
        unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) != WAIT_TIMEOUT }
    }
}

/// The caller supplies paths and switches, never page text. Only the variables explicitly set on the command go with it.
pub fn start_child(own: &Grounds, command: &Command) -> io::Result<(Child, PipeReader)> {
    let program = Path::new(command.get_program());
    let arguments: Vec<_> = command.get_args().map(OsStr::to_owned).collect();
    let mut vars = Vec::new();
    for (key, value) in command.get_envs() {
        if let Some(value) = value {
            let mut pair = key.to_owned();
            pair.push("=");
            pair.push(value);
            vars.extend(wide(&pair));
        }
    }
    vars.push(0);
    let person = Person::of_this_process()?;
    grounds::open(own, &person)?;
    let name = new_name()?;
    let other = denies_the_other(own.kind, ";GA");
    let rights = Rights::parse(&format!("D:(D;;GA;;;RC){other}(A;;GA;;;SY)(A;;GA;;;{})(A;;GA;;;{})(A;;GA;;;{name})", person.name, person.session))?;
    let tokens = person.tokens_for(own.kind, &name, &rights, true)?;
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

    let (reader, writer) = io::pipe()?;
    let log = writer.as_raw_handle();
    // SAFETY: the writer stays open until the child has inherited it.
    worked(unsafe { SetHandleInformation(log, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) })?;
    let passed = [log];
    let jobs = [job.as_raw_handle()];
    let mut attributes = Attributes::new(3)?;
    attributes.add(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &passed)?;
    attributes.add(PROC_THREAD_ATTRIBUTE_JOB_LIST, jobs.as_slice())?;
    attributes.add(PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, std::slice::from_ref(&MITIGATIONS))?;

    let mut line = line_of(program, &arguments);
    let folder = wide(&std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()));
    let mut desktop = wide(&place.name);
    let mut start = STARTUPINFOEXW::default();
    start.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    start.StartupInfo.lpDesktop = desktop.as_mut_ptr();
    start.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    start.StartupInfo.hStdOutput = log;
    start.StartupInfo.hStdError = log;
    start.lpAttributeList = attributes.list();
    let flags = CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT | DETACHED_PROCESS;
    let (own_things, mut started) = (rights.attributes(), PROCESS_INFORMATION::default());
    // SAFETY: every text ends with a zero, and the line may be written to. The attributes, and all that they point to, live until the end of this
    // function. The environment ends with two zeros.
    worked(unsafe {
        CreateProcessAsUserW(
            tokens.kept.as_raw_handle(),
            wide(program.as_os_str()).as_ptr(),
            line.as_mut_ptr(),
            &raw const own_things,
            &raw const own_things,
            1,
            flags,
            vars.as_ptr().cast(),
            folder.as_ptr(),
            (&raw const start).cast(),
            &raw mut started,
        )
    })?;
    // SAFETY: the call has just given both, and nobody else has them.
    let (process, thread) = unsafe { (OwnedHandle::from_raw_handle(started.hProcess), OwnedHandle::from_raw_handle(started.hThread)) };
    let of = thread.as_raw_handle();
    // SAFETY: the thread and the token are open, and the thread has not run yet.
    worked(unsafe { SetThreadToken(&raw const of, tokens.first.as_raw_handle()) })?;
    // SAFETY: the thread is open.
    if unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX {
        return Err(io::Error::last_os_error());
    }
    Ok((Child { process, _job: job, _place: place }, reader))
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
