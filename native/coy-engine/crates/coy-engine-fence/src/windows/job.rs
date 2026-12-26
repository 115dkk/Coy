//! The job of a child that starts processes of its own. The core may end this program at any time, so the last handle ends the job too.
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{ERROR_INVALID_PARAMETER, ERROR_MORE_DATA, WAIT_OBJECT_0};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_BASIC_PROCESS_ID_LIST,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicProcessIdList, JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject};

use super::names::worked;

pub fn new() -> io::Result<OwnedHandle> {
    // SAFETY: a job without a name and with the rights of this process's own things.
    let job = unsafe { CreateJobObjectW(null(), null()) };
    if job.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: it was made just now, and nobody else has it.
    let job = unsafe { OwnedHandle::from_raw_handle(job) };
    limit(&job, false)?;
    Ok(job)
}

fn limit(job: &OwnedHandle, ending: bool) -> io::Result<()> {
    // No limits for windows: a job within this one could not have its own.
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    if ending {
        // While anyone is left to start another process, the job is full.
        limits.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
        limits.BasicLimitInformation.ActiveProcessLimit = 1;
    }
    // SAFETY: the structure belongs to the question, and the call only reads it.
    worked(unsafe { SetInformationJobObject(job.as_raw_handle(), JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32) })
}

pub fn contains(job: &OwnedHandle, process: &OwnedHandle) -> io::Result<bool> {
    let mut inside = 0;
    // SAFETY: both handles are open, and the place for the answer is there for the length of the call.
    worked(unsafe { IsProcessInJob(process.as_raw_handle(), job.as_raw_handle(), &raw mut inside) })?;
    Ok(inside != 0)
}

fn members(job: &OwnedHandle) -> io::Result<Vec<usize>> {
    const HEADER: usize = std::mem::offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList) / size_of::<usize>();
    let mut room = vec![0usize; HEADER + 32];
    loop {
        // SAFETY: the buffer is aligned for the list and at least as large as its header and one number.
        let ok = unsafe {
            QueryInformationJobObject(job.as_raw_handle(), JobObjectBasicProcessIdList, room.as_mut_ptr().cast(), size_of_val(&room[..]) as u32, null_mut())
        };
        if ok == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_MORE_DATA as i32) {
                return Err(error);
            }
        } else {
            // SAFETY: the system filled in the header and the numbers behind it in the same buffer.
            let list = unsafe { &*room.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>() };
            if list.NumberOfProcessIdsInList == list.NumberOfAssignedProcesses {
                return Ok(room[HEADER..][..list.NumberOfProcessIdsInList as usize].to_vec());
            }
        }
        if room.len() > 1 << 20 {
            return Err(io::Error::other("too many processes in the child's job"));
        }
        room.resize(room.len() * 2, 0);
    }
}

fn open(job: &OwnedHandle, number: usize) -> io::Result<Option<OwnedHandle>> {
    // SAFETY: only numbers are given. The process may have ended since the job was asked.
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, number as u32) };
    if handle.is_null() {
        let error = io::Error::last_os_error();
        return if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) { Ok(None) } else { Err(error) };
    }
    // SAFETY: this call alone has the handle. If the number was reused outside the job, leave that process alone.
    let process = unsafe { OwnedHandle::from_raw_handle(handle) };
    Ok(contains(job, &process)?.then_some(process))
}

/// Windows can count zero active processes as soon as it is told to end them, before it closes their files. Hold on to the processes themselves.
pub fn end(job: &OwnedHandle, first: &OwnedHandle) {
    let mut complete = limit(job, true).is_ok();
    let mut processes = Vec::new();
    match members(job) {
        Ok(numbers) => {
            for number in numbers {
                match open(job, number) {
                    Ok(Some(process)) => processes.push(process),
                    Ok(None) => {}
                    Err(_) => complete = false,
                }
            }
        }
        Err(_) => complete = false,
    }
    // SAFETY: the job is ours and still open. Closing it remains a last resort.
    complete &= unsafe { TerminateJobObject(job.as_raw_handle(), 1) } != 0;
    let until = Instant::now() + Duration::from_secs(5);
    for process in std::iter::once(first).chain(&processes) {
        let left = until.saturating_duration_since(Instant::now());
        // SAFETY: the process stays open until after the wait.
        complete &= unsafe { WaitForSingleObject(process.as_raw_handle(), left.as_millis() as u32) } == WAIT_OBJECT_0;
    }
    if !complete {
        eprintln!("WARN could not confirm that every process in the child's job ended");
    }
}
