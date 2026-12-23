//! How long nobody has used this computer: the time since the last key or pointer input anywhere on it, in this window or in
//! another program (Mixdog's `powerMonitor.getSystemIdleTime`). The core asks for it before it archives or deletes an old
//! session, which it does only at a computer at rest (ADR 0020). A number that is too large would have it delete while the
//! person works, so every doubt here ends in a smaller number or in none.

use std::time::Duration;

/// How long the system may take to answer. The core waits three seconds for the whole answer.
const LIMIT: Duration = Duration::from_millis(900);

/// Seconds since the last input; `None` where the system does not tell. Asked on a Tokio runtime.
pub async fn seconds() -> Option<f64> {
    let answer = tokio::time::timeout(LIMIT, ask()).await;
    if answer.is_err() {
        log::debug!("the system did not say in time how long nobody has used it");
    }
    answer.ok().flatten().map(|idle| idle.as_secs_f64())
}

/// Windows tells it for the person who is signed in here. Another one's work at the same computer does not count.
#[cfg(windows)]
async fn ask() -> Option<Duration> {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: `last` is a valid structure for the call to fill, and `cbSize` holds its size, as the call requires.
    let told = unsafe { GetLastInputInfo(&mut last) } != 0;
    // SAFETY: the call takes nothing and cannot fail.
    told.then(|| between(last.dwTime, unsafe { GetTickCount() }))
}

/// From one tick count of Windows to another. The count starts again from zero every 49.7 days. An input that seems to come
/// after `now` (the two calls read the clock one after the other) is one of this moment.
#[cfg(any(windows, test))]
fn between(input: u32, now: u32) -> Duration {
    let passed = now.wrapping_sub(input);
    Duration::from_millis(if passed > u32::MAX / 2 { 0 } else { passed.into() })
}

/// On Wayland only the compositor knows, and of those only GNOME's says it to a program that asks. KDE's
/// `org.freedesktop.ScreenSaver` refuses the question there. On X11 the X server knows.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
async fn ask() -> Option<Duration> {
    if on_wayland(|name| std::env::var(name).ok()) {
        return mutter().await.inspect_err(|error| log::debug!("the compositor does not say how long nobody has used it: {error}")).ok();
    }
    let asked = tokio::task::spawn_blocking(x_server).await.ok()?;
    asked.inspect_err(|error| log::debug!("the X server does not say how long nobody has used it: {error}")).ok()?
}

#[cfg(not(any(windows, target_os = "linux", target_os = "freebsd")))]
async fn ask() -> Option<Duration> {
    None
}

/// Whether the session is a Wayland one, also where this window itself is an X11 one.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn on_wayland(variable: impl Fn(&str) -> Option<String>) -> bool {
    variable("WAYLAND_DISPLAY").is_some_and(|display| !display.is_empty()) || variable("XDG_SESSION_TYPE").is_some_and(|session| session == "wayland")
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
async fn mutter() -> zbus::Result<Duration> {
    let bus = zbus::Connection::session().await?;
    let monitor = "org.gnome.Mutter.IdleMonitor";
    let answer = bus.call_method(Some(monitor), "/org/gnome/Mutter/IdleMonitor/Core", Some(monitor), "GetIdletime", &()).await?;
    Ok(Duration::from_millis(answer.body().deserialize()?))
}

/// The counter `IDLETIME` of the Sync extension: milliseconds since an input of any device. `None` when the server has none, or
/// is Xwayland, which sees the input of X11 windows alone.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn x_server() -> Result<Option<Duration>, Box<dyn std::error::Error + Send + Sync>> {
    use x11rb::connection::RequestConnection;
    use x11rb::protocol::sync::ConnectionExt;

    let (server, _) = x11rb::connect(None)?;
    if server.extension_information("XWAYLAND")?.is_some() {
        return Ok(None);
    }
    server.sync_initialize(3, 1)?.reply()?;
    let counters = server.sync_list_system_counters()?.reply()?.counters;
    let Some(idle) = counters.iter().find(|counter| counter.name == b"IDLETIME") else { return Ok(None) };
    let value = server.sync_query_counter(idle.counter)?.reply()?.counter_value;
    Ok(u64::try_from((i64::from(value.hi) << 32) | i64::from(value.lo)).ok().map(Duration::from_millis))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::between;

    #[test]
    fn a_tick_count_that_began_again_does_not_make_a_long_rest() {
        assert_eq!(between(1_000, 901_000), Duration::from_secs(900));
        assert_eq!(between(u32::MAX - 999, 1_000), Duration::from_secs(2));
        assert_eq!(between(1_016, 1_000), Duration::ZERO, "an input between the two calls");
    }

    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    #[test]
    fn the_x_server_is_not_asked_in_a_wayland_session() {
        let session = |display: &'static str, kind: &'static str| {
            super::on_wayland(move |name| {
                let value = if name == "WAYLAND_DISPLAY" { display } else { kind };
                (!value.is_empty()).then(|| value.to_owned())
            })
        };
        assert!(session("wayland-0", "wayland") && session("wayland-1", "") && session("", "wayland"));
        assert!(!session("", "x11") && !session("", ""));
    }

    /// Needs a display and a person's hands, or `xdotool`: `DISPLAY=:94 cargo test -p coy-desktop idle -- --ignored --nocapture`.
    #[ignore = "needs a display"]
    #[tokio::test]
    async fn the_time_grows_until_a_key_is_pressed() {
        let mut last = super::seconds().await.expect("this system says how long nobody has used it");
        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_secs(12) {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let now = super::seconds().await.unwrap();
            println!("{:5.1} s: nobody for {now:.1} s", start.elapsed().as_secs_f64());
            if now < last {
                return;
            }
            last = now;
        }
        panic!("no input came");
    }
}
