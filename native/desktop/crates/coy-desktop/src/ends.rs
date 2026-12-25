//! The end of the person's session on this computer, or somebody who ends Coy by a signal, as the setup does (docs/adr/0033). The program ends at
//! once and asks nothing: what was typed is kept, and so is how the windows stood.
//!
//! On Windows the platform hears of it by the windows, also by the hidden one of its own, and lets the program quit.

use gpui_kit::App;

#[cfg(windows)]
pub fn follow(_: &mut App) {}

#[cfg(unix)]
pub fn follow(cx: &mut App) {
    use std::io::Read;

    let mut wakes = match imp::signals() {
        Ok(wakes) => wakes,
        Err(error) => return log::warn!("nothing is kept when somebody ends this program: {error}"),
    };
    let (tell, told) = tokio::sync::oneshot::channel();
    let waits = move || {
        if wakes.read_exact(&mut [0]).is_ok() {
            let _ = tell.send(());
        }
    };
    if let Err(error) = std::thread::Builder::new().name("coy-ends".into()).spawn(waits) {
        return log::warn!("nothing is kept when somebody ends this program: {error}");
    }
    cx.spawn(async move |cx| {
        if told.await.is_ok() {
            cx.update(crate::leaving::at_once);
        }
    })
    .detach();
}

#[cfg(unix)]
mod imp {
    use std::io;
    use std::os::fd::IntoRawFd;
    use std::os::unix::net::UnixStream;
    use std::sync::atomic::{AtomicI32, Ordering};

    static WAKE: AtomicI32 = AtomicI32::new(-1);

    /// A second one ends the program as it would have without this.
    extern "C" fn heard(signal: libc::c_int) {
        // SAFETY: both calls may be made in the middle of anything, and `WAKE` stays open for as long as the program runs.
        unsafe {
            libc::signal(signal, libc::SIG_DFL);
            libc::write(WAKE.load(Ordering::Relaxed), [1u8].as_ptr().cast(), 1);
        }
    }

    /// Something can be read once the program is to end.
    pub fn signals() -> io::Result<UnixStream> {
        let (wakes, wake) = UnixStream::pair()?;
        wake.set_nonblocking(true)?;
        WAKE.store(wake.into_raw_fd(), Ordering::Relaxed);
        for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            // SAFETY: `heard` does nothing that a signal handler may not do.
            match unsafe { libc::signal(signal, heard as *const () as libc::sighandler_t) } {
                libc::SIG_ERR => return Err(io::Error::last_os_error()),
                // Whoever has started this wants it to go on, as `nohup` does.
                // SAFETY: as above.
                libc::SIG_IGN => drop(unsafe { libc::signal(signal, libc::SIG_IGN) }),
                _ => {}
            }
        }
        Ok(wakes)
    }
}
