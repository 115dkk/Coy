//! Stands in for the programs of Coy in the setup's tests, and is each of them by its name.
//!
//! - `coy-desktop` has a window, and ends when that is closed. On Linux it ends when it is asked to, as every program.
//! - `coyd` runs until it is told to stop. `coyd ctl` tells it so by the file `stop` beside it, and says that it works on as many tasks as the
//!   file `working` there says.
//! - `Coy`, the starter, writes where it was started into `started` beside it, and is gone.
#![allow(clippy::print_stdout, reason = "the core answers on it")]

use std::path::Path;
use std::time::Duration;

fn main() {
    let this = std::env::current_exe().expect("the program knows where it lies");
    let beside = |name: &str| this.with_file_name(name);
    let given: Vec<_> = std::env::args().skip(1).collect();
    match this.file_stem().and_then(|name| name.to_str()) {
        Some("coyd") if given.first().is_some_and(|first| first == "ctl") => answer(&given, &beside("working"), &beside("stop")),
        Some("coyd") => {
            while !beside("stop").exists() {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        Some("coy-desktop") => window(),
        _ => std::fs::write(beside("started"), std::env::current_dir().expect("there is one").display().to_string()).expect("the folder can be written to"),
    }
}

fn answer(given: &[String], working: &Path, stop: &Path) {
    let has = |switch: &str| given.iter().any(|given| given == switch);
    let working: usize = std::fs::read_to_string(working).ok().and_then(|working| working.trim().parse().ok()).unwrap_or(0);
    if has("--force") || has("--when-idle") && working == 0 {
        std::fs::write(stop, b"").expect("the folder can be written to");
    }
    let running = vec![r#"{"kind":"turn","threadId":null,"turnId":null,"title":"a task"}"#; working].join(",");
    let drain = if has("stop") { r#"{"drainId":"d-1","reason":"userStop","confirmToken":"x","releasing":false}"# } else { "null" };
    println!(r#"{{"state":"serving","version":"0.1.0-pre.2","clients":1,"running":[{running}],"drain":{drain}}}"#);
}

#[cfg(not(windows))]
fn window() {
    std::thread::sleep(Duration::from_secs(120));
}

/// A window that nobody looks at. It says that it is there by the file `open` beside the program.
#[cfg(windows)]
fn window() {
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::w;

    unsafe extern "system" fn called(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if message == WM_DESTROY {
            // SAFETY: the call takes no pointer.
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        // SAFETY: Windows gives what it wants to have back.
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }
    // SAFETY: the names are there as long as the program, and the messages are this thread's.
    unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(called), lpszClassName: w!("stands for Coy"), ..Default::default() };
        RegisterClassW(&class);
        CreateWindowExW(WINDOW_EX_STYLE(0), w!("stands for Coy"), w!("Coy"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 0, 0, 300, 200, None, None, None, None)
            .expect("a window can be opened");
        std::fs::write(std::env::current_exe().expect("it lies somewhere").with_file_name("open"), b"").expect("the folder can be written to");
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            DispatchMessageW(&message);
        }
    }
}
