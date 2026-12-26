//! The icon with a program that has it (`examples/in-the-tray.rs`) and a tray that says what it was asked for.
#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

/// Longer than anything takes that is waited for here.
const PATIENCE: Duration = Duration::from_secs(20);

/// Cargo builds the examples for the tests, in a folder above them.
fn in_the_tray() -> PathBuf {
    let name = Path::new("in-the-tray").with_extension(std::env::consts::EXE_EXTENSION);
    let test = std::env::current_exe().unwrap();
    let mut built = test.ancestors().flat_map(|folder| [folder.join(&name), folder.join("examples").join(&name)]);
    built.find(|path| path.is_file()).expect("cargo test builds the examples")
}

struct Program {
    child: Child,
    tells: Option<ChildStdin>,
    says: Receiver<String>,
}

impl Program {
    fn start(environment: &[(&str, &str)]) -> Program {
        let mut command = Command::new(in_the_tray());
        command.envs(environment.iter().copied()).stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = command.spawn().unwrap();
        let (tell, says) = channel();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        std::thread::spawn(move || lines.map_while(Result::ok).try_for_each(|line| tell.send(line)));
        Program { tells: child.stdin.take(), child, says }
    }

    fn tell(&mut self, line: &str) {
        writeln!(self.tells.as_mut().unwrap(), "{line}").unwrap();
    }

    #[track_caller]
    fn hears(&self, line: &str) {
        assert_eq!(self.says.recv_timeout(PATIENCE).as_deref(), Ok(line));
    }

    fn end(mut self) {
        drop(self.tells.take());
        assert!(self.child.wait().unwrap().success());
        assert_eq!(self.says.try_iter().collect::<Vec<_>>(), Vec::<String>::new(), "nothing more was said");
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(target_os = "linux")]
mod on_the_bus {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use zbus::blocking::{Connection, Proxy, connection};
    use zbus::zvariant::OwnedValue;

    use super::{BufRead, BufReader, Child, Command, PATIENCE, Program, Stdio};

    struct Bus {
        daemon: Child,
        address: String,
    }

    impl Bus {
        fn start() -> Bus {
            let mut daemon = Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"]).stdout(Stdio::piped()).spawn().unwrap();
            let mut address = String::new();
            BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut address).unwrap();
            Bus { daemon, address: address.trim().to_owned() }
        }

        fn connect(&self) -> Connection {
            connection::Builder::address(self.address.as_str()).unwrap().build().unwrap()
        }

        fn has(&self, name: &str) -> bool {
            zbus::blocking::fdo::DBusProxy::new(&self.connect()).unwrap().name_has_owner(name.try_into().unwrap()).unwrap()
        }
    }

    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.daemon.kill();
            let _ = self.daemon.wait();
        }
    }

    /// A panel, as far as the icon sees one.
    #[derive(Clone, Default)]
    struct Watcher(Arc<Mutex<Vec<String>>>);

    #[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
    impl Watcher {
        fn register_status_notifier_item(&self, name: String) {
            self.0.lock().unwrap().push(name);
        }

        #[zbus(property)]
        fn is_status_notifier_host_registered(&self) -> bool {
            true
        }
    }

    impl Watcher {
        fn start(bus: &Bus) -> (Connection, Watcher) {
            let watcher = Watcher::default();
            let there = connection::Builder::address(bus.address.as_str()).unwrap();
            let there = there.serve_at("/StatusNotifierWatcher", watcher.clone()).unwrap().name("org.kde.StatusNotifierWatcher").unwrap();
            (there.build().unwrap(), watcher)
        }

        fn has(&self) -> Vec<String> {
            self.0.lock().unwrap().clone()
        }
    }

    fn until(what: &str, is_so: impl Fn() -> bool) {
        let begun = std::time::Instant::now();
        while !is_so() {
            assert!(begun.elapsed() < PATIENCE, "{what}");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    type Layout = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

    #[test]
    fn the_icon_follows_the_tray_and_does_what_the_person_wants() {
        let bus = Bus::start();
        let mut program = Program::start(&[("DBUS_SESSION_BUS_ADDRESS", &bus.address)]);
        // Nobody shows icons yet. As at the sign-in the panel comes later.
        program.hears("Can(false)");
        let (panel, watcher) = Watcher::start(&bus);
        program.hears("Can(true)");
        assert_eq!(watcher.has(), Vec::<String>::new(), "no icon is wanted yet");

        let name = format!("org.kde.StatusNotifierItem-{}-1", program.child.id());
        program.tell("icon Coy\\n2 tasks");
        until("it is put up", || watcher.has() == std::slice::from_ref(&name));
        let here = bus.connect();
        let item = Proxy::new(&here, name.clone(), "/StatusNotifierItem", "org.kde.StatusNotifierItem").unwrap();
        type Pictures = Vec<(i32, i32, Vec<u8>)>;
        assert_eq!(item.get_property::<String>("Status").unwrap(), "Active");
        let (_, _, title, more) = item.get_property::<(String, Pictures, String, String)>("ToolTip").unwrap();
        assert_eq!((title.as_str(), more.as_str()), ("Coy", "2 tasks"));
        let pictures = item.get_property::<Pictures>("IconPixmap").unwrap();
        assert!(pictures.len() > 4 && pictures.iter().all(|(width, height, pixels)| pixels.len() == (width * height * 4) as usize));

        // The menu, as a panel reads it, and a click in it.
        let menu = item.get_property::<zbus::zvariant::OwnedObjectPath>("Menu").unwrap();
        let menu = Proxy::new(&here, name.clone(), menu, "com.canonical.dbusmenu").unwrap();
        let (_, (_, _, lines)) = menu.call::<_, _, (u32, Layout)>("GetLayout", &(0, -1, Vec::<String>::new())).unwrap();
        let lines: Vec<Layout> = lines.into_iter().map(|line| line.try_into().unwrap()).collect();
        let label = |line: &Layout| line.1.get("label").map(|label| label.downcast_ref::<String>().unwrap()).unwrap_or_default();
        assert_eq!(lines.iter().map(label).collect::<Vec<_>>(), ["2__tasks & more", "", "Open Coy", "New task", "Quit Coy"]);
        menu.call::<_, _, ()>("Event", &(lines[3].0, "clicked", OwnedValue::from(0), 0u32)).unwrap();
        program.hears("Act(NewTask, None)");
        // The window can come to the front with what the desktop gives for that, and once only.
        item.call::<_, _, ()>("ProvideXdgActivationToken", &"a token").unwrap();
        item.call::<_, _, ()>("Activate", &(0, 0)).unwrap();
        program.hears("Act(Open, Some(\"a token\"))");
        item.call::<_, _, ()>("Activate", &(0, 0)).unwrap();
        program.hears("Act(Open, None)");

        // It says something else, and is not put up a second time.
        program.tell("marked Coy");
        until("the mark", || item.call::<_, _, OwnedValue>("Nothing", &()).is_err() && status(&here, &name) == "NeedsAttention");
        assert_eq!(watcher.has(), std::slice::from_ref(&name));

        // The panel ends and another one comes: there it is once.
        drop(panel);
        program.hears("Can(false)");
        until("it is taken away", || !bus.has(&name));
        let (_panel, watcher) = Watcher::start(&bus);
        program.hears("Can(true)");
        assert_eq!(watcher.has(), std::slice::from_ref(&name));

        program.tell("none");
        until("it is not wanted any more", || !bus.has(&name));
        program.end();
    }

    /// Asked of the item itself: a proxy keeps what it has read.
    fn status(bus: &Connection, name: &str) -> String {
        let ask = ("org.kde.StatusNotifierItem", "Status");
        let answer = bus.call_method(Some(name), "/StatusNotifierItem", Some("org.freedesktop.DBus.Properties"), "Get", &ask).unwrap();
        answer.body().deserialize::<zbus::zvariant::Value>().unwrap().try_into().unwrap()
    }

    #[test]
    fn without_a_message_bus_there_is_no_tray() {
        let mut program = Program::start(&[("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nowhere/at/all")]);
        program.hears("Can(false)");
        program.tell("icon Coy");
        program.end();
    }
}

#[cfg(windows)]
mod in_explorer {
    use std::ptr::null;

    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::Shell::{NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIN_SELECT, NOTIFYICONDATAW, Shell_NotifyIconW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, IsWindow, RegisterWindowMessageW, SendMessageW, WM_APP, WM_CLOSE};

    use super::{PATIENCE, Program};

    fn window(class: &str) -> HWND {
        let class: Vec<u16> = class.encode_utf16().chain([0]).collect();
        // SAFETY: the name ends with a zero and lives until the call is over. Any title will do.
        unsafe { FindWindowW(class.as_ptr(), null()) }
    }

    /// Whether the tray does this with the icon of that window. It takes each icon once only.
    fn notify(what: u32, window: HWND) -> bool {
        // SAFETY: zeros are a valid value of each field, and the size says how much of them there is. A window that is gone is an answer as well.
        unsafe {
            let mut data: NOTIFYICONDATAW = std::mem::zeroed();
            (data.cbSize, data.hWnd, data.uID, data.uFlags) = (size_of::<NOTIFYICONDATAW>() as u32, window, 1, NIF_TIP);
            Shell_NotifyIconW(what, &raw const data) != 0
        }
    }

    #[test]
    fn the_icon_is_there_once_and_goes() {
        let mut program = Program::start(&[]);
        let there = !window("Shell_TrayWnd").is_null();
        program.hears(&format!("Can({there})"));
        program.tell("icon Coy");
        if !there {
            println!("there is no taskbar here, so nothing more can be tried");
            return;
        }
        let begun = std::time::Instant::now();
        let icon = window("Coy.Tray");
        assert!(!icon.is_null());
        while !notify(NIM_MODIFY, icon) {
            assert!(begun.elapsed() < PATIENCE, "the icon is put up");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(!notify(NIM_ADD, icon), "it is there");
        // Explorer says that it has begun anew, although it knows the icon.
        let created: Vec<u16> = "TaskbarCreated".encode_utf16().chain([0]).collect();
        // SAFETY: the name ends with a zero and lives as long as this is called. The message carries nothing.
        let begins_anew = || unsafe { SendMessageW(icon, RegisterWindowMessageW(created.as_ptr()), 0, 0) };
        begins_anew();
        assert!(!notify(NIM_ADD, icon), "it is still there");
        // Explorer has forgotten it.
        assert!(notify(NIM_DELETE, icon));
        assert!(!notify(NIM_DELETE, icon), "it was there once");
        begins_anew();
        assert!(!notify(NIM_ADD, icon), "it is there again");

        // SAFETY: the message carries two numbers.
        unsafe { SendMessageW(icon, WM_APP + 1, 0, NIN_SELECT as isize) };
        program.hears("Act(Open, None)");
        // As the setup asks a Coy to end that has no window.
        // SAFETY: the message carries nothing.
        unsafe { SendMessageW(icon, WM_CLOSE, 0, 0) };
        program.hears("Ends");

        program.tell("none");
        let begun = std::time::Instant::now();
        while notify(NIM_MODIFY, icon) {
            assert!(begun.elapsed() < PATIENCE, "the icon is taken away");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        program.end();
        // SAFETY: it takes whatever was a window once.
        assert_eq!(unsafe { IsWindow(icon) }, 0, "nothing of it is left");
    }
}
