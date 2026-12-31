//! A terminal says nothing about whether the desktop of this version works.
use coy_home::{Home, TERMINAL};
use std::io;
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let Ok(program) = std::env::current_exe().and_then(|path| path.canonicalize()) else {
        eprintln!("coy: cannot locate the folder containing bin/{TERMINAL}");
        return ExitCode::FAILURE;
    };
    let root = program.ancestors().nth(2).unwrap_or(&program);
    if start(&Home::at(root)).is_err() {
        eprintln!("coy: nothing to start in {}", root.display());
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn start(home: &Home) -> io::Result<()> {
    let state = home.state()?;
    let program = [state.current(), state.previous()]
        .into_iter()
        .flatten()
        .map(|version| home.version(&version).join("core").join(TERMINAL))
        .find(|path| path.is_file())
        .ok_or(io::ErrorKind::NotFound)?;
    launch(&program)
}

#[cfg(unix)]
fn launch(program: &Path) -> io::Result<()> {
    coy_start::exec(program, std::env::args_os().skip(1))
}

#[cfg(windows)]
fn launch(program: &Path) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle as _;
    use std::ptr::null;
    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
    };

    // Ctrl+C is for the program. Unlike ignoring it here, a handler is not inherited.
    unsafe extern "system" fn handled(event: u32) -> i32 {
        i32::from(matches!(event, CTRL_C_EVENT | CTRL_BREAK_EVENT))
    }
    // SAFETY: the handler is static.
    unsafe { SetConsoleCtrlHandler(Some(handled), 1) };
    let mut child = std::process::Command::new(program).args(std::env::args_os().skip(1)).spawn()?;
    // Whoever ends this one means the program. The job is closed with this process and ends what is in it: the program alone, because the core
    // that it has started goes on working after the terminal is closed.
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
    // SAFETY: the job has no name, the size is that of the limits, and the child is held until it has ended.
    unsafe {
        let job = CreateJobObjectW(null(), null());
        if SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32) != 0 {
            AssignProcessToJobObject(job, child.as_raw_handle());
        }
    }
    // An `ExitCode` has only the lowest byte.
    std::process::exit(child.wait()?.code().unwrap_or(1));
}
