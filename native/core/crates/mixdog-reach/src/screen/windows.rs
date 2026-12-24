use std::io;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};

use mixdog_spawn::owned::{OwnedChild, OwnedCommand, OwnedPipes};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows_sys::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
use windows_sys::Win32::Security::{GetTokenInformation, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows_sys::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTS_SESSIONSTATE_UNLOCK, WTSActive, WTSFreeMemory, WTSINFOEXW, WTSQuerySessionInformationW,
    WTSSessionInfoEx,
};
use windows_sys::Win32::System::StationsAndDesktops::{
    CloseDesktop, CreateDesktopW, DESKTOP_CREATEWINDOW, DESKTOP_READOBJECTS, DESKTOP_SWITCHDESKTOP, GetUserObjectInformationW, HDESK, OpenInputDesktop,
    SwitchDesktop, UOI_IO, UOI_NAME,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use super::{Desktop, Stage, Trip};

struct Desk(HDESK);

// SAFETY: desktop handles are process-wide. No thread joins this desktop beyond the lifetime of its creator thread.
unsafe impl Send for Desk {}

impl Drop for Desk {
    fn drop(&mut self) {
        // SAFETY: the handle was opened or created here, never borrowed from GetThreadDesktop.
        unsafe { CloseDesktop(self.0) };
    }
}

fn checked(success: i32) -> io::Result<()> {
    if success == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

// OpenInputDesktop can return the future input desktop of a disconnected session.
fn unlocked() -> io::Result<()> {
    let mut data = null_mut();
    let mut size = 0;
    // SAFETY: WTS allocates the buffer. Inspect only the supported level of a full structure.
    unsafe {
        checked(WTSQuerySessionInformationW(WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut data, &mut size))?;
        let active = !data.is_null() && size as usize >= size_of::<WTSINFOEXW>() && {
            let info = &*data.cast::<WTSINFOEXW>();
            info.Level == 1 && info.Data.WTSInfoExLevel1.SessionState == WTSActive && info.Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_UNLOCK as i32
        };
        WTSFreeMemory(data.cast());
        if !active {
            return Err(io::Error::other("pairing needs an active, unlocked Windows session"));
        }
    }
    Ok(())
}

fn user_sid() -> io::Result<String> {
    let mut token = null_mut();
    let mut buffer = [0usize; 64];
    let mut size = 0;
    let mut sid = null_mut();
    // SAFETY: the buffer is aligned for TOKEN_USER and holds its SID through the conversion. The token belongs to us.
    unsafe {
        checked(OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token))?;
        let _token = OwnedHandle::from_raw_handle(token);
        checked(GetTokenInformation(token, TokenUser, buffer.as_mut_ptr().cast(), size_of_val(&buffer) as u32, &mut size))?;
        checked(ConvertSidToStringSidW((*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut sid))?;
        let mut end = 0;
        while *sid.add(end) != 0 {
            end += 1;
        }
        let text = String::from_utf16(std::slice::from_raw_parts(sid, end));
        LocalFree(sid.cast());
        text.map_err(io::Error::other)
    }
}

impl Desktop for Desk {
    fn input() -> io::Result<Self> {
        unlocked()?;
        // SAFETY: no hooks across accounts, no inheritance. An invisible station cannot open an input desktop.
        let desk = unsafe { OpenInputDesktop(0, 0, DESKTOP_READOBJECTS | DESKTOP_SWITCHDESKTOP) };
        if desk.is_null() { Err(io::Error::last_os_error()) } else { Ok(Self(desk)) }
    }

    fn name(&self) -> io::Result<String> {
        name(self.0)
    }

    fn create(name: &str) -> io::Result<Self> {
        let name: Vec<_> = name.encode_utf16().chain([0]).collect();
        // A protected DACL, not the window station's inherited permissions.
        let acl: Vec<_> = format!("D:P(A;;GA;;;SY)(A;;GA;;;{})", user_sid()?).encode_utf16().chain([0]).collect();
        let mut descriptor = null_mut();
        // SAFETY: both strings are terminated. The descriptor lives through CreateDesktopW, which copies it.
        unsafe {
            checked(ConvertStringSecurityDescriptorToSecurityDescriptorW(acl.as_ptr(), SDDL_REVISION_1, &mut descriptor, null_mut()))?;
            let attributes = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: descriptor, bInheritHandle: 0 };
            let desk = CreateDesktopW(name.as_ptr(), null(), null(), 0, DESKTOP_CREATEWINDOW | DESKTOP_READOBJECTS | DESKTOP_SWITCHDESKTOP, &attributes);
            let result = if desk.is_null() { Err(io::Error::last_os_error()) } else { Ok(Self(desk)) };
            LocalFree(descriptor);
            result
        }
    }

    fn has_input(&self) -> io::Result<bool> {
        let mut input = 0i32;
        // SAFETY: UOI_IO returns a BOOL for a desktop handle.
        checked(unsafe { GetUserObjectInformationW(self.0, UOI_IO, (&raw mut input).cast(), size_of_val(&input) as u32, null_mut()) })?;
        Ok(input != 0)
    }

    fn switch(&self) -> io::Result<()> {
        // SAFETY: both handles were opened with DESKTOP_SWITCHDESKTOP.
        checked(unsafe { SwitchDesktop(self.0) })
    }
}

fn name(desk: HDESK) -> io::Result<String> {
    let mut name = [0u16; 256];
    // SAFETY: the buffer size is in bytes. An unreadable or overlong name is never Default.
    checked(unsafe { GetUserObjectInformationW(desk, UOI_NAME, name.as_mut_ptr().cast(), size_of_val(&name) as u32, null_mut()) })?;
    let end = name.iter().position(|&c| c == 0).ok_or(io::ErrorKind::InvalidData)?;
    String::from_utf16(&name[..end]).map_err(io::Error::other)
}

fn prepare() -> io::Result<Trip<Desk>> {
    let mut random = [0; 16];
    // SAFETY: the system RNG fills exactly this array.
    if unsafe { BCryptGenRandom(null_mut(), random.as_mut_ptr(), random.len() as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) } < 0 {
        return Err(io::Error::other("could not name the pairing desktop"));
    }
    Trip::prepare(random)
}

// Fields drop in this order, even on unwinding. Return before killing a hung screen.
struct Screen {
    trip: Trip<Desk>,
    _child: OwnedChild,
}
impl Stage for Screen {
    fn show(&mut self) -> io::Result<()> {
        self.trip.show()
    }
    fn leave(&mut self) {
        self.trip.leave()
    }
}

async fn launch(command: OwnedCommand) -> io::Result<(OwnedPipes, Screen)> {
    // CreateDesktopW assigns the desktop to the calling thread. Never use a runtime worker for that.
    let (send, receive) = tokio::sync::oneshot::channel();
    let creator = std::thread::Builder::new().name("reach-desktop".into()).spawn(move || {
        let result = prepare();
        let _ = send.send(());
        result
    })?;
    receive.await.map_err(io::Error::other)?;
    let trip = creator.join().map_err(|_| io::Error::other("the desktop thread ended"))??;
    // A core that is killed cannot bring the person back. Windows does so when nobody holds the desktop any more, but in about one of eight
    // times it then shows nothing, until something else switches desktops. The program can go back in order: it ends when its input does, and
    // switches first (`WayBack` in coy-desktop).
    let (child, pipes) = OwnedChild::spawn(&command.desktop(&trip.name).ends_itself()).await?;
    Ok((pipes, Screen { trip, _child: child }))
}

pub(crate) async fn start(command: OwnedCommand) -> io::Result<(OwnedPipes, Box<dyn Stage>)> {
    let (pipes, screen) = launch(command).await?;
    Ok((pipes, Box::new(screen)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, Write};
    use std::time::Duration;
    use windows_sys::Win32::System::StationsAndDesktops::GetThreadDesktop;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentThreadId, TerminateProcess};

    // Re-enter this test executable as a windowless screen without a second test for nextest to schedule.
    const ROLE: &str = "COY_TEST_PAIRING_SCREEN";
    #[tokio::test]
    async fn a_killed_screen_gives_back_the_input_desktop() {
        if std::env::var_os(ROLE).is_some() {
            mixdog_spawn::owned::hold_to_parent().unwrap();
            // SAFETY: the current thread owns this borrowed handle.
            let own = name(unsafe { GetThreadDesktop(GetCurrentThreadId()) }).unwrap();
            writeln!(io::stdout().lock(), "ready:{own}").unwrap();
            let mut line = String::new();
            io::stdin().read_line(&mut line).unwrap();
            assert_eq!(line.trim(), "stop");
            // SAFETY: only this test's screen process is terminated.
            unsafe { TerminateProcess(GetCurrentProcess(), 7) };
            return;
        }
        let command = OwnedCommand::new(std::env::current_exe().unwrap()).arg("a_killed_screen_gives_back_the_input_desktop").arg("--nocapture").env(ROLE, "1");
        let (mut pipes, mut screen) = launch(command).await.expect("an interactive Windows session with an unlocked Default desktop");
        let (send, receive) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            for line in io::BufReader::new(pipes.output).lines().map_while(Result::ok) {
                if let Some((_, desk)) = line.split_once("ready:") {
                    let _ = send.send(desk.to_owned());
                    return;
                }
            }
        });
        let desk = mixdog_rt::time::timeout(Duration::from_secs(15), receive).await.expect("screen not ready").unwrap();
        assert_eq!(desk, screen.trip.name);
        assert!(screen.trip.desks.as_ref().unwrap().back.has_input().unwrap());
        screen.show().expect("SwitchDesktop must work on this runner");
        assert_eq!(Desk::input().unwrap().name().unwrap(), desk);
        writeln!(pipes.input, "stop").unwrap();
        let ended = mixdog_rt::time::timeout(Duration::from_secs(5), screen._child.reaped().wait()).await.unwrap();
        assert!(matches!(ended, mixdog_spawn::owned::Reaped::Exited(status) if status.code()==Some(7)));
        drop(screen);
        super::super::ordinary::<Desk>().expect("the core returned to Default without the program's help");
    }
}
