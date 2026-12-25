//! The tray of Windows (`Shell_NotifyIconW`). The icon belongs to a window that nobody sees, which hears what is done with it. It is a top-level
//! one: a window for messages alone hears nothing of the taskbar.
//!
//! When Explorer starts again it knows no icons, and says so to every top-level window (`TaskbarCreated`). The same is said when the scale of the
//! screen changes, and then the icons are still there. So it is put up only where changing it fails, and stands there once.

use std::cell::Cell;
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread::JoinHandle;

use windows_sys::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, GetDC, ReleaseDC};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, GetSystemMetricsForDpi, SetThreadDpiAwarenessContext};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_SELECT, NINF_KEY, NOTIFYICON_VERSION_4, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, ChangeWindowMessageFilterEx, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow,
    DispatchMessageW, FindWindowW, GetMessageW, GetSystemMetrics, HICON, ICONINFO, KillTimer, MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG, MSGFLT_ALLOW,
    PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SM_CXSMICON, SM_MENUDROPALIGNMENT, SetForegroundWindow, SetMenuDefaultItem,
    SetTimer, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTALIGN, TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_APP, WM_CLOSE, WM_CONTEXTMENU,
    WM_DESTROY, WM_DISPLAYCHANGE, WM_NULL, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};

use super::{Act, Face, Heard, Hears, Line, picture};

/// What is done with the icon.
const DONE: u32 = WM_APP + 1;
/// Another face is wanted.
const WANTED: u32 = WM_APP + 2;
const GO: u32 = WM_APP + 3;
/// The key in the place of the button.
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;
const ICON: u32 = 1;
const AGAIN: usize = 1;
/// How long it is waited before the icon is tried again: at the sign-in the taskbar may come after Coy.
const FIRST_PAUSE: u32 = 1000;
const LONGEST_PAUSE: u32 = 60_000;
/// So many characters a tooltip holds, with the end.
const TOOLTIP: usize = 128;

pub struct Icon {
    window: isize,
    wants: Arc<Mutex<Option<Face>>>,
    thread: Option<JoinHandle<()>>,
}

impl Icon {
    pub fn follow(name: &str, hears: Hears) -> std::io::Result<Icon> {
        let wants = Arc::new(Mutex::new(None));
        let (tell, told) = mpsc::channel();
        let (name, wanted) = (name.to_owned(), wants.clone());
        let thread = std::thread::Builder::new().name("tray".into()).spawn(move || run(&name, wanted, hears, &tell))?;
        let window = told.recv().unwrap_or_else(|_| Err(std::io::ErrorKind::BrokenPipe.into()))?;
        Ok(Icon { window, wants, thread: Some(thread) })
    }

    pub fn show(&self, face: Option<Face>) {
        *lock(&self.wants) = face;
        // SAFETY: a message to a window of this program, or to none when it has gone.
        unsafe { PostMessageW(self.window as HWND, WANTED, 0, 0) };
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: as above.
        unsafe { PostMessageW(self.window as HWND, GO, 0, 0) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn lock(wants: &Mutex<Option<Face>>) -> MutexGuard<'_, Option<Face>> {
    wants.lock().unwrap_or_else(PoisonError::into_inner)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

struct State {
    window: HWND,
    /// The number of `TaskbarCreated`.
    taskbar: u32,
    wants: Arc<Mutex<Option<Face>>>,
    hears: Hears,
    picture: Cell<HICON>,
    drawn: Cell<Option<(u32, bool)>>,
    up: Cell<bool>,
    said: Cell<Option<bool>>,
    pause: Cell<u32>,
}

thread_local! {
    /// That of this thread's window. It is never borrowed: a menu that is open runs the messages by itself, and they come in here once more.
    static STATE: Cell<*const State> = const { Cell::new(null()) };
}

fn run(name: &str, wants: Arc<Mutex<Option<Face>>>, hears: Hears, tell: &mpsc::Sender<std::io::Result<isize>>) {
    // SAFETY: plain calls of the system with texts that outlive them. The state outlives the window, whose messages come on this thread only.
    unsafe {
        // Otherwise the system says that every screen has 96 dots for an inch, and stretches the picture.
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let (class, module) = (wide(&format!("{name}.Tray")), GetModuleHandleW(null()));
        let of_class = WNDCLASSW { lpfnWndProc: Some(hear), hInstance: module, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&raw const of_class);
        let title = wide(name);
        let window = CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), title.as_ptr(), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), module, null());
        if window.is_null() {
            let _ = tell.send(Err(std::io::Error::last_os_error()));
            return;
        }
        let taskbar = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        // A Coy that runs as the administrator would not be told by Explorer, which does not.
        ChangeWindowMessageFilterEx(window, taskbar, MSGFLT_ALLOW, null_mut());
        let state = Box::new(State {
            window,
            taskbar,
            wants,
            hears,
            picture: Cell::new(null_mut()),
            drawn: Cell::new(None),
            up: Cell::new(false),
            said: Cell::new(None),
            pause: Cell::new(FIRST_PAUSE),
        });
        STATE.set(&raw const *state);
        let _ = tell.send(Ok(window as isize));
        state.place();
        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&raw mut message, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&raw const message);
        }
        STATE.set(null());
        state.take_away();
        if !state.picture.get().is_null() {
            DestroyIcon(state.picture.get());
        }
    }
}

unsafe extern "system" fn hear(window: HWND, message: u32, wide: WPARAM, long: LPARAM) -> LRESULT {
    let state = STATE.get();
    // SAFETY: `run` sets it while the state lives, and takes it back before that goes.
    let Some(state) = (unsafe { state.as_ref() }) else {
        // SAFETY: as the system has called this.
        return unsafe { DefWindowProcW(window, message, wide, long) };
    };
    match message {
        WANTED | WM_SETTINGCHANGE | WM_DISPLAYCHANGE => state.place(),
        WM_TIMER if wide == AGAIN => state.place(),
        _ if message == state.taskbar => state.place(),
        DONE => match long as u32 & 0xffff {
            NIN_SELECT | NIN_KEYSELECT => (state.hears)(Heard::Act(Act::Open, None)),
            // Where the icon stands, with a sign: a screen may be to the left of the first one.
            WM_CONTEXTMENU => state.open_menu(i32::from(wide as u16 as i16), i32::from((wide >> 16) as u16 as i16)),
            _ => {}
        },
        WM_CLOSE => (state.hears)(Heard::Ends),
        GO => {
            state.take_away();
            // SAFETY: the window of this thread.
            unsafe { DestroyWindow(window) };
        }
        // SAFETY: ends the loop of this thread.
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        // SAFETY: as the system has called this.
        _ => return unsafe { DefWindowProcW(window, message, wide, long) },
    }
    0
}

impl State {
    /// Has the icon be as it is wanted, and says whether there is a tray for it.
    fn place(&self) {
        let face = lock(&self.wants).clone();
        // SAFETY: plain questions.
        let taskbar = unsafe { FindWindowW(wide("Shell_TrayWnd").as_ptr(), null()) };
        let can = match &face {
            Some(face) => {
                self.draw(taskbar, face.marked);
                let data = self.data(face);
                self.up.set(notify(NIM_MODIFY, &data) || self.add(&data));
                self.up.get()
            }
            None => {
                self.take_away();
                !taskbar.is_null()
            }
        };
        // SAFETY: a timer of this thread's window.
        unsafe {
            if can {
                KillTimer(self.window, AGAIN);
                self.pause.set(FIRST_PAUSE);
            } else {
                SetTimer(self.window, AGAIN, self.pause.get(), None);
                self.pause.set((self.pause.get() * 2).min(LONGEST_PAUSE));
            }
        }
        if self.said.replace(Some(can)) != Some(can) {
            (self.hears)(Heard::Can(can));
        }
    }

    fn add(&self, data: &NOTIFYICONDATAW) -> bool {
        if !notify(NIM_ADD, data) {
            // SAFETY: a plain question.
            log::info!("no icon in the tray: {}", unsafe { GetLastError() });
            return false;
        }
        // Without this what is done with the icon would come as with Windows 95.
        notify(NIM_SETVERSION, data);
        true
    }

    fn take_away(&self) {
        if self.up.replace(false) {
            notify(NIM_DELETE, &self.data(&Face::default()));
        }
    }

    /// Draws the picture for the scale that the taskbar has now.
    fn draw(&self, taskbar: HWND, marked: bool) {
        // SAFETY: plain questions. Without a taskbar the first answer is 0.
        let size = unsafe {
            let dpi = GetDpiForWindow(taskbar);
            GetSystemMetricsForDpi(SM_CXSMICON, if dpi == 0 { 96 } else { dpi })
        };
        let size = u32::try_from(size).ok().filter(|size| (8..=256).contains(size)).unwrap_or(16);
        if self.drawn.get() != Some((size, marked))
            && let Some(icon) = icon(size, &picture::draw(size, marked))
        {
            self.drawn.set(Some((size, marked)));
            let before = self.picture.replace(icon);
            if !before.is_null() {
                // SAFETY: an icon of this program that nothing uses any more: the tray has made a copy.
                unsafe { DestroyIcon(before) };
            }
        }
    }

    fn data(&self, face: &Face) -> NOTIFYICONDATAW {
        // SAFETY: a plain structure, for which zeros are fine.
        let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = self.window;
        data.uID = ICON;
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = DONE;
        data.hIcon = self.picture.get();
        data.szTip = tooltip(&face.tooltip);
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        data
    }

    fn open_menu(&self, x: i32, y: i32) {
        let lines = lock(&self.wants).as_ref().map(|face| face.menu.clone()).unwrap_or_default();
        // SAFETY: a menu that is made, shown and thrown away here, with texts that outlive the calls.
        let chosen = unsafe {
            let menu = CreatePopupMenu();
            for (at, line) in lines.iter().enumerate() {
                let label = |words: &str| wide(&words.replace('&', "&&"));
                match line {
                    Line::Rule => AppendMenuW(menu, MF_SEPARATOR, 0, null()),
                    Line::Says(words) => AppendMenuW(menu, MF_STRING | MF_GRAYED, at + 1, label(words).as_ptr()),
                    Line::Does(_, words) => AppendMenuW(menu, MF_STRING, at + 1, label(words).as_ptr()),
                };
                if matches!(line, Line::Does(Act::Open, _)) {
                    SetMenuDefaultItem(menu, at as u32 + 1, 0);
                }
            }
            // Only the menu of a window that is in front closes when something else is clicked, and it needs a message after it to notice.
            SetForegroundWindow(self.window);
            let side = if GetSystemMetrics(SM_MENUDROPALIGNMENT) == 0 { TPM_LEFTALIGN } else { TPM_RIGHTALIGN };
            let at = POINT { x, y };
            let how = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | side;
            let chosen = TrackPopupMenuEx(menu, how, at.x, at.y, self.window, null());
            PostMessageW(self.window, WM_NULL, 0, 0);
            DestroyMenu(menu);
            chosen
        };
        if let Some(Line::Does(act, _)) = usize::try_from(chosen - 1).ok().and_then(|at| lines.get(at)) {
            (self.hears)(Heard::Act(*act, None));
        }
    }
}

fn notify(what: u32, data: &NOTIFYICONDATAW) -> bool {
    // SAFETY: the structure is whole and says how large it is.
    unsafe { Shell_NotifyIconW(what, data) != 0 }
}

/// What is too long ends where a character ends.
fn tooltip(words: &str) -> [u16; TOOLTIP] {
    let mut tip = [0; TOOLTIP];
    let mut at = 0;
    for character in words.chars() {
        let mut units = [0; 2];
        let units = character.encode_utf16(&mut units);
        if at + units.len() >= TOOLTIP {
            break;
        }
        tip[at..at + units.len()].copy_from_slice(units);
        at += units.len();
    }
    tip
}

fn icon(size: u32, rgba: &[u8]) -> Option<HICON> {
    let side = i32::try_from(size).ok()?;
    // SAFETY: the bitmap has `size` rows of `size` pixels of four bytes, and `rgba` has as many. Everything that is made here is given back.
    unsafe {
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: side,
            // From the top.
            biHeight: -side,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let screen = GetDC(null_mut());
        let mut pixels = null_mut();
        let colors = CreateDIBSection(screen, &raw const info, DIB_RGB_COLORS, &raw mut pixels, null_mut(), 0);
        ReleaseDC(null_mut(), screen);
        if colors.is_null() {
            return None;
        }
        let pixels = std::slice::from_raw_parts_mut(pixels.cast::<u8>(), rgba.len());
        for (bgra, rgba) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(rgba.as_chunks::<4>().0) {
            *bgra = [rgba[2], rgba[1], rgba[0], rgba[3]];
        }
        // The alpha says what is seen. The mask is asked for all the same: a row of it is filled up to 16 bits.
        let clear = vec![0u8; (size.div_ceil(16) * 2 * size) as usize];
        let mask = CreateBitmap(side, side, 1, 1, clear.as_ptr().cast());
        let of_icon = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: colors };
        let icon = CreateIconIndirect(&raw const of_icon);
        DeleteObject(mask);
        DeleteObject(colors);
        (!icon.is_null()).then_some(icon)
    }
}

#[cfg(test)]
mod tests {
    use super::{TOOLTIP, tooltip};

    #[test]
    fn a_long_tooltip_ends_with_a_whole_character() {
        let long = tooltip(&format!("{}😀", "a".repeat(TOOLTIP - 2)));
        assert_eq!((long[TOOLTIP - 3], long[TOOLTIP - 2], long[TOOLTIP - 1]), (u16::from(b'a'), 0, 0));
        assert_eq!(String::from_utf16_lossy(&tooltip("작업 2개")[..6]), "작업 2개\0");
    }
}
