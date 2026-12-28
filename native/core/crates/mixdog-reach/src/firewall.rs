//! The Windows firewall's answer about this program and TCP port, not a probe of a phone's route.
use crate::state::Firewall;
use std::os::windows::ffi::OsStrExt;
use windows::Win32::NetworkManagement::WindowsFirewall::{INetFwMgr, NET_FW_IP_PROTOCOL_TCP, NET_FW_IP_VERSION_ANY, NetFwMgr};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Variant::{VARIANT, VT_BOOL};
use windows::core::BSTR;

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: paired with the successful initialization on this thread, after releasing the manager.
        unsafe { CoUninitialize() };
    }
}

fn query(port: u16, path: &std::path::Path) -> Option<Firewall> {
    let image = BSTR::from_wide(&path.as_os_str().encode_wide().collect::<Vec<_>>());
    // SAFETY: a fresh thread owns COM, the manager and both output variants. A null local address asks about all interfaces.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
        let _com = Apartment;
        let manager: INetFwMgr = CoCreateInstance(&NetFwMgr, None, CLSCTX_INPROC_SERVER).ok()?;
        let (mut allowed, mut restricted) = (VARIANT::default(), VARIANT::default());
        manager.IsPortAllowed(&image, NET_FW_IP_VERSION_ANY, i32::from(port), &BSTR::new(), NET_FW_IP_PROTOCOL_TCP, &mut allowed, &mut restricted).ok()?;
        if allowed.Anonymous.Anonymous.vt != VT_BOOL {
            return None;
        }
        // Allowed for at least some peers, possibly restricted to the local subnet.
        Some(if allowed.Anonymous.Anonymous.Anonymous.boolVal.as_bool() { Firewall::Allowed } else { Firewall::Blocked })
    }
}

/// The first firewall prompt can stay behind the pairing screen. Recheck the answer while the port is open.
/// No COM call can hold up acceptance or shutdown. Dropping the watch disconnects the worker, even between checks.
pub(crate) async fn watch(port: u16, path: Option<std::path::PathBuf>, mut publish: impl FnMut(Option<Firewall>)) {
    use std::time::Duration;
    let (send, mut answers) = tokio::sync::watch::channel(None);
    let (stop, stopped) = std::sync::mpsc::channel::<()>();
    let worker = std::thread::Builder::new().name("reach-firewall".into()).spawn(move || {
        loop {
            let answer = path.as_deref().and_then(|path| query(port, path));
            let delay = if answer == Some(Firewall::Allowed) { 60 } else { 5 };
            if send.send(answer).is_err() || !matches!(stopped.recv_timeout(Duration::from_secs(delay)), Err(std::sync::mpsc::RecvTimeoutError::Timeout)) {
                break;
            }
        }
    });
    if worker.is_ok() {
        while answers.changed().await.is_ok() {
            let answer = *answers.borrow_and_update();
            publish(answer);
        }
    }
    drop(stop);
    std::future::pending().await
}
