//! An administrator's rights: whether this program has them, how it starts itself with them, and to whom a program belongs.
use super::shell::with_com;
use super::{wide, windows_folder};
use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::path::Path;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::Foundation::{ERROR_CANCELLED, ERROR_INVALID_PARAMETER, HANDLE, HWND, WAIT_OBJECT_0};
use windows::Win32::Security::{EqualSid, GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{IsUserAnAdmin, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::PCWSTR;

/// The dialog, once it is there. Windows' question comes to the front for the window that asks it, and without one it may wait in the taskbar.
pub static WINDOW: AtomicIsize = AtomicIsize::new(0);

pub fn is_administrator() -> bool {
    // SAFETY: the call takes nothing.
    unsafe { IsUserAnAdmin() }.as_bool()
}

/// Windows asks the person, or somebody who has an administrator's password. This waits for the answer, and then for the program.
pub fn as_administrator(program: &Path, arguments: &[OsString]) -> io::Result<Option<u8>> {
    let (verb, program, folder) = (wide("runas"), wide(program), wide(windows_folder()));
    let arguments = wide(command_line(arguments));
    let mut asks = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // The process is given back, all is done when the call comes back, and what goes wrong is said here and not in a box of Windows'.
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        hwnd: HWND(std::ptr::with_exposed_provenance_mut(WINDOW.load(Ordering::Relaxed) as usize)),
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(program.as_ptr()),
        lpParameters: PCWSTR(arguments.as_ptr()),
        lpDirectory: PCWSTR(folder.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // What the shell has for this may be made of COM.
    // SAFETY: every text ends with a zero and outlives the call, and the size is that of the structure.
    if let Err(error) = with_com(|| unsafe { ShellExecuteExW(&mut asks) }) {
        return if error.code() == ERROR_CANCELLED.to_hresult() { Ok(None) } else { Err(error.into()) };
    }
    if asks.hProcess.is_invalid() {
        return Err(io::Error::other("Windows does not say which process it has started"));
    }
    // SAFETY: the handle was just given to this program, and nobody else closes it.
    let process = unsafe { OwnedHandle::from_raw_handle(asks.hProcess.0) };
    let handle = HANDLE(process.as_raw_handle());
    let mut code = 0;
    // SAFETY: the handle is open until the end of this function.
    unsafe {
        if WaitForSingleObject(handle, INFINITE) != WAIT_OBJECT_0 {
            return Err(io::Error::last_os_error());
        }
        GetExitCodeProcess(handle, &mut code)?;
    }
    Ok(Some(u8::try_from(code).unwrap_or(u8::MAX)))
}

/// The arguments as one text, from which a program gets them back as they were. That takes two rules (`CommandLineToArgvW`): what has a blank in it
/// stands in quotation marks, and a backslash counts for itself but before such a mark, where it is written twice.
fn command_line(arguments: &[OsString]) -> OsString {
    let [quote, backslash, blank] = br#""\ "#.map(u16::from);
    let mut line = Vec::new();
    for argument in arguments {
        line.extend((!line.is_empty()).then_some(blank));
        line.push(quote);
        let mut backslashes = 0;
        for unit in argument.encode_wide() {
            if unit == quote {
                line.extend(std::iter::repeat_n(backslash, backslashes + 1));
            }
            backslashes = if unit == backslash { backslashes + 1 } else { 0 };
            line.push(unit);
        }
        line.extend(std::iter::repeat_n(backslash, backslashes));
        line.push(quote);
    }
    OsString::from_wide(&line)
}

/// Whether the process `id` runs for the account that this one runs for, with whatever rights. One that has ended by now is in nobody's way, and
/// one that does not let itself be asked belongs to somebody else.
pub fn is_own(id: u32) -> bool {
    // SAFETY: the call takes no pointer.
    let process = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) } {
        // SAFETY: the handle was just opened, and nobody else closes it.
        Ok(process) => unsafe { OwnedHandle::from_raw_handle(process.0) },
        Err(error) => return error.code() == ERROR_INVALID_PARAMETER.to_hresult(),
    };
    // SAFETY: the call takes nothing, and what it gives back stands for this process and is never closed.
    let this = unsafe { GetCurrentProcess() };
    match (account(HANDLE(process.as_raw_handle())), account(this)) {
        // SAFETY: each has the account's number behind it, to which it points, in the same piece of memory.
        (Ok(one), Ok(other)) => unsafe { EqualSid((*one.as_ptr().cast::<TOKEN_USER>()).User.Sid, (*other.as_ptr().cast::<TOKEN_USER>()).User.Sid) }.is_ok(),
        _ => false,
    }
}

/// A `TOKEN_USER`, and after it what it points to. The numbers are as wide as a pointer, so that it lies where one has to.
fn account(process: HANDLE) -> io::Result<Vec<usize>> {
    let mut token = HANDLE::default();
    // SAFETY: the process is open, and `token` has room for the answer.
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token)? };
    // SAFETY: the handle was just opened, and nobody else closes it.
    let token = unsafe { OwnedHandle::from_raw_handle(token.0) };
    // The number of an account has 68 bytes at most.
    let mut user = vec![0_usize; 32];
    let mut length = 0;
    // SAFETY: the token is open, and the size is that of `user` in bytes.
    unsafe { GetTokenInformation(HANDLE(token.as_raw_handle()), TokenUser, Some(user.as_mut_ptr().cast()), size_of_val(&user[..]) as u32, &mut length)? };
    Ok(user)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Shell::CommandLineToArgvW;

    #[test]
    fn a_program_gets_its_arguments_back_as_they_were() {
        let given = ["--take", r"C:\Users\한 글\AppData\Local\Coy\downloads\", "", r"\\", r#"a "b" \"c\\"#, "a\tb", "--uninstall"];
        // The first word is the program, for which there are other rules.
        let line = wide(format!("coy-setup.exe {}", command_line(&given.map(OsString::from)).to_str().unwrap()));
        let mut count = 0;
        // SAFETY: the line ends with a zero, and what comes back is as many texts as `count` says. Nobody gives the memory back in a test.
        let read: Vec<_> = unsafe {
            let read = CommandLineToArgvW(PCWSTR(line.as_ptr()), &mut count);
            std::slice::from_raw_parts(read, count as usize).iter().map(|text| text.to_string().unwrap()).collect()
        };
        assert_eq!(read[1..], given);
    }

    /// Windows asks nobody who has the rights already, as on GitHub's runners. Whoever has none is not to be asked by a test.
    #[test]
    fn the_second_program_says_how_it_ended() {
        if !is_administrator() {
            eprintln!("not tried: Windows would ask for an administrator's rights");
            return;
        }
        let test = ["--exact", "windows::rights::tests::ends_with_a_number", "--ignored"].map(OsString::from);
        assert_eq!(as_administrator(&std::env::current_exe().unwrap(), &test).unwrap(), Some(27));
        assert!(as_administrator(Path::new(r"C:\there is\none.exe"), &[]).is_err());
    }

    #[test]
    #[ignore = "another test runs it as a program of its own"]
    fn ends_with_a_number() {
        std::process::exit(27);
    }

    #[test]
    fn a_process_belongs_to_an_account() {
        assert!(is_own(std::process::id()));
        assert!(is_own(0x7fff_fff0), "there is none, and nobody has to wait for it");
    }
}
