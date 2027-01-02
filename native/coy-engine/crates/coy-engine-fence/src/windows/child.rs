//! A child that starts processes of its own (ADR 0040). It keeps the rights of its first thread until its scripts call RevertToSelf.
use std::ffi::{OsStr, OsString};
use std::io::{self, PipeReader};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::process::Command;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_TIMEOUT};
use windows_sys::Win32::Security::TOKEN_QUERY;
use windows_sys::Win32::System::SystemServices::SECURITY_MANDATORY_LOW_RID;
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, DETACHED_PROCESS, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, OpenProcessToken,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, PROCESS_INFORMATION, ResumeThread,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, SetThreadToken, TerminateProcess, WaitForSingleObject,
};

use super::grounds;
use super::job;
use super::names::{Rights, denies_the_others, wide, worked};
use super::start::{Attributes, MITIGATIONS, Place};
use super::token::{Person, new_name, seen};
use crate::Grounds;

/// Dropping the job ends the child and all that it has started.
pub struct Child {
    process: OwnedHandle,
    job: OwnedHandle,
    _place: Place,
}

impl Child {
    pub fn ended(&self) -> bool {
        // SAFETY: the child handle is held until this call returns.
        unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) != WAIT_TIMEOUT }
    }

    /// What it has ended with.
    pub fn code(&self) -> Option<u32> {
        let mut code = 0;
        // SAFETY: the child handle is held until this call returns, which writes one number.
        (self.ended() && unsafe { GetExitCodeProcess(self.process.as_raw_handle(), &raw mut code) } != 0).then_some(code)
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        job::end(&self.job, &self.process);
    }
}

/// Look at the process that Windows made, not the token that it was given. The core's job alone does not hold this child to its parent.
fn verify(process: &OwnedHandle, job: &OwnedHandle) -> io::Result<()> {
    let mut token = null_mut();
    // SAFETY: the process is open, the call writes one handle and gives it to us on success.
    let token = unsafe {
        worked(OpenProcessToken(process.as_raw_handle(), TOKEN_QUERY, &raw mut token))?;
        OwnedHandle::from_raw_handle(token)
    };
    let (level, restricted) = seen(&token)?;
    check(level, restricted, job::contains(job, process)?)
}

fn check(level: u32, restricted: bool, inside: bool) -> io::Result<()> {
    if level != SECURITY_MANDATORY_LOW_RID as u32 || !restricted || !inside {
        return Err(io::Error::other(format!("the child's fence did not hold: level {level:#x}, restricted {restricted}, in its job {inside}")));
    }
    Ok(())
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
    let other = denies_the_others(own.kind, ";GA");
    let rights = Rights::parse(&format!("D:(D;;GA;;;RC){other}(A;;GA;;;SY)(A;;GA;;;{})(A;;GA;;;{})(A;;GA;;;{name})", person.name, person.session))?;
    let tokens = person.tokens_for(own.kind, &name, &rights, true)?;
    // Gecko cannot run our self check. Try its siblings with the child's token before creating it.
    // SAFETY: the token is live and this thread reverts before continuing.
    worked(unsafe { windows_sys::Win32::Security::ImpersonateLoggedOnUser(tokens.kept.as_raw_handle()) })?;
    let reached = crate::bait::siblings(&own.others).into_iter().any(|attempt| attempt.worked);
    // SAFETY: this thread just impersonated the child.
    worked(unsafe { windows_sys::Win32::Security::RevertToSelf() })?;
    if reached {
        return Err(io::Error::other("the child can reach another engine's folder"));
    }
    let place = Place::new(&person, own.kind)?;
    let job = job::new()?;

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
    let child = Child { process, job, _place: place };
    if let Err(error) = verify(&child.process, &child.job) {
        // The child may not be in our job. Do not leave a suspended process behind.
        // SAFETY: this is the process just created and it has not run yet.
        unsafe { TerminateProcess(child.process.as_raw_handle(), 1) };
        return Err(error);
    }
    let of = thread.as_raw_handle();
    // SAFETY: the thread and the token are open, and the thread has not run yet.
    worked(unsafe { SetThreadToken(&raw const of, tokens.first.as_raw_handle()) })?;
    // SAFETY: the thread is open.
    if unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX {
        return Err(io::Error::last_os_error());
    }
    Ok((child, reader))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Kind;
    use std::fs;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
    use windows_sys::Win32::Security::RevertToSelf;

    #[test]
    fn every_part_of_the_fence_is_required_before_resume() {
        assert!(check(0x1000, true, true).is_ok());
        assert!(check(0x2000, true, true).is_err());
        assert!(check(0x1000, false, true).is_err());
        assert!(check(0x1000, true, false).is_err());
    }

    fn helper() -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args(["--exact", "system::child::tests::hold_the_profile"]);
        command
    }

    #[test]
    fn hold_the_profile() {
        let Some(profile) = std::env::var_os("COY_FENCE_TEST_HOLD").map(PathBuf::from) else { return };
        // SAFETY: as Gecko does, the first thread gives up the token of the start.
        worked(unsafe { RevertToSelf() }).unwrap();
        if std::env::var_os("COY_FENCE_TEST_PAGE").is_none() {
            // Unlike Servo, Gecko has the person's name in its token. The kind alone keeps it out of both other profiles.
            for other in ["here", "web"] {
                let file = profile.with_file_name(other).join("cookies");
                assert!(fs::read(&file).is_err());
                assert!(fs::File::options().append(true).open(file).is_err());
            }
            let status = helper().env("COY_FENCE_TEST_PAGE", "1").status().unwrap();
            assert!(status.success());
        } else {
            let _file = fs::File::options().create_new(true).write(true).share_mode(0).open(profile.join("held")).unwrap();
            fs::write(profile.join("ready"), "").unwrap();
            std::thread::sleep(Duration::from_secs(20));
        }
    }

    #[test]
    fn dropping_the_child_waits_for_its_pages_to_let_go_of_the_profile() {
        let root = std::env::temp_dir().join(format!("coy-fence-child-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let person = Person::of_this_process().unwrap();
        for (kind, name) in [(Kind::Here, "here"), (Kind::Web, "web")] {
            let other = root.join(name);
            fs::create_dir(&other).unwrap();
            fs::write(other.join("cookies"), "secret").unwrap();
            grounds::open(&Grounds { kind, write: vec![other], ..Grounds::default() }, &person).unwrap();
        }
        let profile = root.join("gecko");
        fs::create_dir(&profile).unwrap();
        let grounds = Grounds { kind: Kind::Gecko, write: vec![profile.clone()], ..Grounds::default() };
        let mut command = helper();
        command.env("SystemRoot", std::env::var_os("SystemRoot").unwrap()).env("COY_FENCE_TEST_HOLD", &profile);
        let (child, _log) = start_child(&grounds, &command).unwrap();
        let until = Instant::now() + Duration::from_secs(10);
        let ready = profile.join("ready");
        while !ready.exists() {
            assert!(!child.ended() && Instant::now() < until, "the page did not start");
            std::thread::yield_now();
        }
        assert!(fs::remove_file(profile.join("held")).is_err());
        assert!(verify(&child.process, &job::new().unwrap()).is_err());
        // Keep the job open: killing by closing its last handle would not end anything here.
        let _job = child.job.try_clone().unwrap();
        let process = child.process.try_clone().unwrap();
        drop(child);
        // SAFETY: the copy of the handle is still open.
        assert_eq!(unsafe { WaitForSingleObject(process.as_raw_handle(), 0) }, WAIT_OBJECT_0);
        fs::remove_dir_all(root).unwrap();
    }
}
