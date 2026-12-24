//! The desk on Windows. The core starts this program on a desktop of its own, which nobody sees before the core switches to it:
//! the person's is the one the input goes to while the program starts. Windows lets a thread without windows join it, which is
//! how the picture of it is taken. The program itself also switches back at the end, so that a core that is gone leaves nobody
//! behind on an empty desktop.

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap, CreateCompatibleDC, CreateDCW, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    EnumDisplayMonitors, GetDIBits, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, SRCCOPY, SelectObject,
};
use windows_sys::Win32::System::StationsAndDesktops::{
    CloseDesktop, DESKTOP_READOBJECTS, DESKTOP_SWITCHDESKTOP, DESKTOP_WRITEOBJECTS, GetThreadDesktop, GetUserObjectInformationW, HDESK, OpenInputDesktop,
    SetThreadDesktop, SwitchDesktop, UOI_NAME,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI, SetThreadDpiAwarenessContext};
use windows_sys::Win32::UI::Input::Ime::ImmDisableIME;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetCursorPos, GetWindowLongPtrW, GetWindowRect, HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, USER_DEFAULT_SCREEN_DPI, WS_CLIPSIBLINGS, WS_POPUP, WS_VISIBLE,
};
use windows_sys::core::{BOOL, w};

use super::{Handle, Monitor, Seen};
use crate::pairing_screen::backdrop::Picture;

/// Lets no input method load into this program, before its first window: on a desktop of its own some show a black screen or never come
/// to rest (https://keepass.info/help/kb/sec_desk.html), and nothing is written here.
pub fn no_input_method() {
    // SAFETY: the call takes a number alone. All ones: every thread of the program.
    if unsafe { ImmDisableIME(u32::MAX) } == 0 {
        log::warn!("the input method could not be switched off");
    }
}

/// A desktop this program opened.
struct Opened(HDESK);

// SAFETY: a handle of a desktop is a number of the whole process, good on every thread.
unsafe impl Send for Opened {}
// SAFETY: as above, and nothing changes it.
unsafe impl Sync for Opened {}

impl Opened {
    /// The desktop the person is on now.
    fn input() -> Option<Opened> {
        // SAFETY: the call takes numbers alone; what it gives back is looked at below.
        let desktop = unsafe { OpenInputDesktop(0, 0, DESKTOP_READOBJECTS | DESKTOP_WRITEOBJECTS | DESKTOP_SWITCHDESKTOP) };
        (!desktop.is_null()).then_some(Opened(desktop))
    }

    fn name(&self) -> Option<Vec<u16>> {
        name(self.0)
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        // SAFETY: the handle is this value's own and is not used after it. Refused while a thread is still on it; the end of the
        // process closes it then.
        unsafe { CloseDesktop(self.0) };
    }
}

fn name(desktop: HDESK) -> Option<Vec<u16>> {
    let mut name = [0_u16; 256];
    let mut bytes = 0;
    // SAFETY: `name` and `bytes` are written to while the call runs, and it is told how many bytes `name` has.
    let read = unsafe { GetUserObjectInformationW(desktop, UOI_NAME, name.as_mut_ptr().cast(), size_of_val(&name) as u32, &mut bytes) };
    (read != 0).then(|| name.into_iter().take_while(|unit| *unit != 0).collect())
}

/// The name of the desktop this thread draws on.
fn own_name() -> Option<Vec<u16>> {
    // SAFETY: the calls take no memory of ours, and the handle they give is not to be closed.
    name(unsafe { GetThreadDesktop(GetCurrentThreadId()) })
}

pub struct Desk {
    own: Option<Vec<u16>>,
}

impl Desk {
    /// Called by the thread that draws.
    pub fn open() -> Option<Desk> {
        Some(Desk { own: own_name() })
    }

    pub fn monitors(&self) -> Vec<Monitor> {
        monitors()
    }

    /// GPUI knows each monitor itself. This is for one it does not know yet.
    pub fn logical(&self, monitor: &Monitor, _: f32) -> [f32; 4] {
        let scale = monitor.scale.unwrap_or(1.);
        [monitor.left as f32, monitor.top as f32, monitor.width as f32, monitor.height as f32].map(|value| value / scale)
    }

    /// Whether the desktop this program draws on is the one the person sees.
    pub fn is_before_the_person(&self) -> bool {
        self.own.is_none() || Opened::input().and_then(|input| input.name()) == self.own
    }

    /// Puts each window over the whole of its monitor, above all others and without the edges Windows gives an ordinary one. Not
    /// to be called while GPUI is at work: Windows tells a window of its new size before this returns.
    pub fn place(&self, windows: &[(Handle, Monitor)]) {
        for (window, monitor) in windows {
            self.place_one(*window, monitor);
        }
    }

    fn place_one(&self, window: Handle, monitor: &Monitor) {
        let window = window.0 as isize as *mut core::ffi::c_void;
        let style = WS_POPUP | WS_VISIBLE | WS_CLIPSIBLINGS;
        let mut is = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let (width, height) = (monitor.width as i32, monitor.height as i32);
        // SAFETY: Windows checks the handle of a window itself and refuses one that is gone; `is` lives through the call that fills it.
        unsafe {
            GetWindowRect(window, &mut is);
            let there = (is.left, is.top, is.right - is.left, is.bottom - is.top) == (monitor.left, monitor.top, width, height);
            if there && GetWindowLongPtrW(window, GWL_STYLE) as u32 == style {
                return;
            }
            SetWindowLongPtrW(window, GWL_STYLE, style as isize);
            if SetWindowPos(window, HWND_TOPMOST, monitor.left, monitor.top, width, height, SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_SHOWWINDOW) == 0 {
                log::warn!("a window could not be placed: {}", std::io::Error::last_os_error());
            }
        }
    }

    /// Gives a window the keyboard.
    pub fn focus(&self, window: Handle) {
        // SAFETY: Windows checks the handle itself and refuses that of a window that is gone.
        unsafe { SetForegroundWindow(window.0 as isize as *mut core::ffi::c_void) };
    }
}

unsafe extern "system" fn note_monitor(monitor: HMONITOR, _: HDC, _: *mut RECT, found: LPARAM) -> BOOL {
    // SAFETY: `found` is the list that `monitors` handed over, which nobody else touches until the call that brought it here is over.
    unsafe { (*(found as *mut Vec<HMONITOR>)).push(monitor) };
    1
}

fn monitors() -> Vec<Monitor> {
    let mut found: Vec<HMONITOR> = Vec::new();
    // SAFETY: `note_monitor` is called before this returns and never after, so `found` is there for it.
    unsafe { EnumDisplayMonitors(null_mut(), null(), Some(note_monitor), &raw mut found as LPARAM) };
    let read = |handle: HMONITOR| {
        let empty = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, rcMonitor: empty, rcWork: empty, dwFlags: 0 };
        let (mut across, mut down) = (USER_DEFAULT_SCREEN_DPI, USER_DEFAULT_SCREEN_DPI);
        // SAFETY: `info` is a valid structure for the call to fill, and `cbSize` holds its size, as the call requires.
        if unsafe { GetMonitorInfoW(handle, &mut info) } == 0 {
            return None;
        }
        // SAFETY: both numbers live through the call; they keep what they hold when it fails.
        unsafe { GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut across, &mut down) };
        let RECT { left, top, right, bottom } = info.rcMonitor;
        let (width, height) = (u32::try_from(right - left).ok()?, u32::try_from(bottom - top).ok()?);
        // The number GPUI knows a display by.
        Some(Monitor { id: handle as u64, left, top, width, height, scale: Some(across as f32 / USER_DEFAULT_SCREEN_DPI as f32) })
    };
    found.into_iter().filter_map(read).collect()
}

/// Called by a thread that has no window: it joins the person's desktop to look at it.
pub fn look_around() -> Seen {
    let Some(input) = Opened::input() else { return Seen::default() };
    // SAFETY: the calls change this thread alone, which has no window, and `input` is open while they run.
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if SetThreadDesktop(input.0) == 0 {
            log::info!("the desktop could not be joined: {}", std::io::Error::last_os_error());
            return Seen::default();
        }
    }
    let mut pointer = POINT { x: 0, y: 0 };
    // SAFETY: `pointer` is a valid structure for the call to fill.
    let pointer = (unsafe { GetCursorPos(&mut pointer) } != 0).then_some((pointer.x, pointer.y));
    Seen::of(pointer, monitors(), |monitor| monitor.scale.unwrap_or(1.), picture)
}

/// What `monitor` shows now, from the desktop this thread is on.
fn picture(monitor: &Monitor) -> Option<Picture> {
    let (width, height) = (monitor.width as i32, monitor.height as i32);
    let mut pixels = vec![0_u8; monitor.width as usize * monitor.height as usize * 4];
    // SAFETY: the structure holds numbers alone, and zero is one of each.
    let mut format: BITMAPINFO = unsafe { std::mem::zeroed() };
    format.bmiHeader = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        // From the top down.
        biHeight: -height,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        ..format.bmiHeader
    };
    // SAFETY: `pixels` has four bytes for each of the width times height pixels that `format` asks for, so `GetDIBits` stays inside
    // it; a call that is given a handle that could not be made fails, and each handle is given back once.
    let rows = unsafe {
        let screen = CreateDCW(w!("DISPLAY"), null(), null(), null());
        let memory = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let before = SelectObject(memory, bitmap);
        let copied = BitBlt(memory, 0, 0, width, height, screen, monitor.left, monitor.top, SRCCOPY | CAPTUREBLT);
        // `GetDIBits` wants the bitmap out of the context.
        SelectObject(memory, before);
        let rows = if copied == 0 { 0 } else { GetDIBits(memory, bitmap, 0, height as u32, pixels.as_mut_ptr().cast(), &mut format, DIB_RGB_COLORS) };
        DeleteObject(bitmap);
        DeleteDC(memory);
        DeleteDC(screen);
        rows
    };
    if rows != height {
        log::info!("no picture of the desktop: {rows} of {height} rows");
        return None;
    }
    Picture::opaque(monitor.width as usize, monitor.height as usize, pixels)
}

/// The desktop the person was on when the program started.
pub struct WayBack {
    to: Opened,
    own: Vec<u16>,
}

impl WayBack {
    /// `None` when the program stands on that desktop itself.
    pub fn remember() -> Option<WayBack> {
        let (to, own) = (Opened::input()?, own_name()?);
        (to.name()? != own).then_some(WayBack { to, own })
    }

    /// Takes the person back, when they are on this program's desktop. The lock screen and a consent of Windows' are left alone.
    pub fn take(&self) {
        // SAFETY: `to` is open as long as this value is there.
        if Opened::input().and_then(|input| input.name()).as_ref() == Some(&self.own) && unsafe { SwitchDesktop(self.to.0) } == 0 {
            log::warn!("the person's desktop did not come back: {}", std::io::Error::last_os_error());
        }
    }
}
