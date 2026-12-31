//! Shortcuts, the entry under "Installed apps", and the programs that run.
use super::{leaving, rights, wide, windows_folder};
use crate::plan::{COMPUTER, Entry, IDENTITY, Places, Shortcut, Value};
use crate::system::{Program, System, answer};
use coy_home::{Home, SignIn};
use std::ffi::OsString;
use std::io::{self, ErrorKind};
use std::os::windows::ffi::OsStringExt as _;
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::Win32::Foundation::{HWND, LPARAM, PROPERTYKEY, WPARAM};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantChangeType};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile,
    STGM_READ,
};
use windows::Win32::System::ProcessStatus::K32EnumProcesses;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    FOLDERID_CommonPrograms, FOLDERID_Desktop, FOLDERID_LocalAppData, FOLDERID_Programs, FOLDERID_PublicDesktop, FOLDERID_RoamingAppData, IShellItem,
    IShellLinkW, IStartMenuPinnedList, KF_FLAG_DEFAULT, SHCreateItemFromParsingName, SHGetKnownFolderPath, ShellLink, StartMenuPin,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, EnumWindows, FindWindowExW, GW_OWNER, GetWindow, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
};
use windows::core::{BOOL, GUID, HSTRING, Interface as _, PCWSTR, w};
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE};

/// `System.AppUserModel.ID` (propkey.h).
const APP_USER_MODEL_ID: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 5 };

impl Places {
    pub fn usual() -> Option<Self> {
        let person = std::env::home_dir().filter(|person| person.is_absolute())?;
        let set = std::env::var_os("COY_HOME").filter(|set| !set.is_empty()).map(PathBuf::from);
        let home = Home::usual()?;
        Some(Self {
            command: crate::CommandPlace::usual(false),
            part: home.part().map(Path::to_owned),
            home,
            menu: known_folder(&FOLDERID_Programs)?,
            // It may lie in OneDrive, or somewhere else that the person has chosen.
            desktop: known_folder(&FOLDERID_Desktop),
            entry: Some(coy_home::ENTRY.into()),
            notifications: Some(format!(r"Software\Classes\AppUserModelId\{IDENTITY}")),
            // Gecko does not start without these empty folders (coy-gecko's gecko.rs). The second one lies in the person's own part of a shared Coy.
            leftovers: [(FOLDERID_RoamingAppData, "Coy"), (FOLDERID_LocalAppData, r"Coy\Gecko engine")]
                .iter()
                .filter_map(|(id, name)| Some(known_folder(id)?.join(name)))
                .collect(),
            sign_in: SignIn::usual("Coy", IDENTITY),
            data: crate::plan::is_data(set.unwrap_or_else(|| person.join(".coy")), &person),
            person,
        })
    }

    pub fn for_all() -> Option<Self> {
        Some(Self {
            command: crate::CommandPlace::usual(true),
            home: Home::for_all()?,
            menu: known_folder(&FOLDERID_CommonPrograms)?,
            desktop: known_folder(&FOLDERID_PublicDesktop),
            entry: Some(format!("{COMPUTER}{}", coy_home::ENTRY)),
            notifications: None,
            leftovers: Vec::new(),
            sign_in: None,
            part: None,
            data: None,
            person: "%USERPROFILE%".into(),
        })
    }
}

/// Where a key lies, and its name there.
fn hive(key: &str) -> (&'static Key, &str) {
    key.strip_prefix(COMPUTER).map_or((CURRENT_USER, key), |key| (LOCAL_MACHINE, key))
}

fn known_folder(id: &GUID) -> Option<PathBuf> {
    // SAFETY: the text that comes back ends with a zero, and is given back to Windows after it was copied.
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let folder = PathBuf::from(OsString::from_wide(path.as_wide()));
        CoTaskMemFree(Some(path.0.cast_const().cast()));
        Some(folder)
    }
}

/// The shell is made of COM, which each thread has to be told about.
pub(crate) fn with_com<T>(work: impl FnOnce() -> T) -> T {
    // SAFETY: the calls belong together, and nothing of COM is left over when `work` is through.
    unsafe {
        let begun = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let done = work();
        // It may have been told otherwise before. Then it is not for us to end it.
        if begun.is_ok() {
            CoUninitialize();
        }
        done
    }
}

pub struct ThisSystem;

impl System for ThisSystem {
    fn make_shortcut(&self, shortcut: &Shortcut) -> io::Result<()> {
        std::fs::create_dir_all(shortcut.path.parent().ok_or(ErrorKind::InvalidInput)?)?;
        // SAFETY: the objects are the shell's own, and every text outlives the call that it goes to.
        with_com(|| unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&HSTRING::from(shortcut.leads_to.as_path()))?;
            link.SetWorkingDirectory(&HSTRING::from(shortcut.starts_in.as_path()))?;
            link.SetIconLocation(&HSTRING::from(shortcut.icon.as_path()), 0)?;
            let store: IPropertyStore = link.cast()?;
            // A text is a `BSTR` here, and the shell keeps the ones of this property as the other kind.
            let mut identity = PROPVARIANT::default();
            PropVariantChangeType(&mut identity, &PROPVARIANT::from(IDENTITY), Default::default(), VT_LPWSTR)?;
            store.SetValue(&APP_USER_MODEL_ID, &identity)?;
            store.Commit()?;
            link.cast::<IPersistFile>()?.Save(&HSTRING::from(shortcut.path.as_path()), true)
        })
        .map_err(io::Error::from)
    }

    fn remove_shortcut(&self, shortcut: &Shortcut) -> io::Result<()> {
        if !shortcut.path.is_file() || !read_shortcut(&shortcut.path).is_ok_and(|(leads_to, _)| is_same(&leads_to, &shortcut.leads_to)) {
            return Ok(());
        }
        // The person may have pinned it. Microsoft wants every program to take that back before its shortcut goes.
        // SAFETY: the objects are the shell's own, and the path outlives the call.
        let unpinned = with_com(|| unsafe {
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(shortcut.path.as_path()), None)?;
            let pinned: IStartMenuPinnedList = CoCreateInstance(&StartMenuPin, None, CLSCTX_INPROC_SERVER)?;
            pinned.RemoveFromList(&item)
        });
        if let Err(error) = unpinned {
            log::info!("{} stays pinned if it was: {error}", shortcut.path.display());
        }
        std::fs::remove_file(&shortcut.path)
    }

    fn write_entry(&self, entry: &Entry) -> io::Result<()> {
        let (hive, key) = hive(&entry.key);
        let key = hive.create(key)?;
        for (name, value) in &entry.values {
            match value {
                Value::Text(text) => key.set_string(name, text)?,
                Value::Number(number) => key.set_u32(name, *number)?,
            }
        }
        Ok(())
    }

    fn has_key(&self, key: &str) -> bool {
        let (hive, key) = hive(key);
        hive.open(key).is_ok()
    }

    fn remove_key(&self, key: &str) -> io::Result<()> {
        if !self.has_key(key) {
            return Ok(());
        }
        let (hive, key) = hive(key);
        Ok(hive.remove_tree(key)?)
    }

    fn today(&self) -> Option<String> {
        // SAFETY: the call takes nothing.
        let now = unsafe { GetLocalTime() };
        Some(format!("{:04}{:02}{:02}", now.wYear, now.wMonth, now.wDay))
    }

    fn running(&self, folder: &Path) -> Vec<Program> {
        let Ok(real) = folder.canonicalize() else { return Vec::new() };
        // The processes with their paths as this program writes them, without the prefix that Windows gives to real ones.
        let program = |id: u32| {
            let path = coy_home::program_of(id)?;
            Some(Program { id, path: folder.join(path.strip_prefix(&real).ok()?) })
        };
        processes().into_iter().filter_map(program).collect()
    }

    fn close(&self, program: &Program) {
        /// Asks each window of the process in `data` to close, as the cross in its corner does.
        unsafe extern "system" fn ask(window: HWND, data: LPARAM) -> BOOL {
            // SAFETY: Windows gives a window that is there. The calls ask about it and leave it a message, and do not wait for it.
            unsafe {
                // Those that nobody sees belong to the program's inside, and those with an owner go with it.
                if owner_of(window) as isize == data.0 && IsWindowVisible(window).as_bool() && GetWindow(window, GW_OWNER).is_err() {
                    let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            true.into()
        }
        fn owner_of(window: HWND) -> u32 {
            let mut owner = 0;
            // SAFETY: the call asks about a window, and is content if that has gone.
            unsafe { GetWindowThreadProcessId(window, Some(&mut owner)) };
            owner
        }
        // A Coy that can wait in the tray would do that when its windows are closed. The window of its icon has all of it end.
        let mut of_icon = HWND::default();
        // SAFETY: the call asks for a window by its class, the next one after the last.
        while let Ok(next) = unsafe { FindWindowExW(None, Some(of_icon), w!("Coy.Tray"), None) } {
            if owner_of(next) == program.id {
                // SAFETY: the call leaves a message, and does not wait for it.
                let _ = unsafe { PostMessageW(Some(next), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                return;
            }
            of_icon = next;
        }
        // SAFETY: `ask` is called before this comes back, and gets a number and no pointer.
        let _ = unsafe { EnumWindows(Some(ask), LPARAM(program.id as isize)) };
    }

    fn ask_core(&self, coyd: &Path, arguments: &[&str]) -> io::Result<String> {
        // It is a program for a console, and would open one.
        answer(Command::new(coyd).args(arguments).creation_flags(CREATE_NO_WINDOW.0))
    }

    fn start(&self, shortcut: &Shortcut) -> io::Result<()> {
        // Somebody may have started the setup as an administrator, out of habit. Coy runs what a model asks for, and is not to inherit that. The
        // Explorer that runs already opens the shortcut with the person's own rights.
        if self.is_administrator() && shortcut.path.is_file() {
            return Command::new(windows_folder().join("explorer.exe")).arg(&shortcut.path).spawn().map(drop);
        }
        let coy = Command::new(&shortcut.leads_to).current_dir(&shortcut.starts_in).spawn()?;
        // The right to come to the front is handed on, as the starter does.
        // SAFETY: the call takes no pointer.
        let _ = unsafe { AllowSetForegroundWindow(coy.id()) };
        Ok(())
    }

    /// The Explorer that runs already opens it, whatever rights this program has.
    fn open(&self, folder: &Path) -> io::Result<()> {
        Command::new(windows_folder().join("explorer.exe")).arg(folder).spawn().map(drop)
    }

    fn leave(&self, copy: &Path, is_for_all: bool) -> io::Result<()> {
        leaving::leave(copy, is_for_all)
    }

    fn is_own(&self, program: &Program) -> bool {
        rights::is_own(program.id)
    }

    fn is_administrator(&self) -> bool {
        rights::is_administrator()
    }

    fn as_administrator(&self, program: &Path, arguments: &[OsString]) -> io::Result<Option<u8>> {
        rights::as_administrator(program, arguments)
    }

    /// Only an administrator makes a folder in `C:\Program Files`, and what is in one there has the rights that Windows gives to all of them.
    fn keep_for_the_administrator(&self, _: &Home) -> io::Result<()> {
        Ok(())
    }
}

fn processes() -> Vec<u32> {
    let mut ids = vec![0_u32; 1024];
    loop {
        let mut bytes = 0;
        // SAFETY: the size is that of `ids`, in bytes.
        if !unsafe { K32EnumProcesses(ids.as_mut_ptr(), size_of_val(&ids[..]) as u32, &mut bytes) }.as_bool() {
            return Vec::new();
        }
        let count = bytes as usize / size_of::<u32>();
        // If all of it is full, there may be more.
        if count < ids.len() {
            ids.truncate(count);
            return ids;
        }
        ids.resize(ids.len() * 2, 0);
    }
}

fn is_same(one: &Path, other: &Path) -> bool {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    // The starter may be gone already, and Windows does not care for capital letters.
    real(one) == real(other) || one.as_os_str().eq_ignore_ascii_case(other.as_os_str())
}

/// Where a shortcut leads, and the id that it has, if it has one.
pub fn read_shortcut(path: &Path) -> io::Result<(PathBuf, Option<String>)> {
    let path = wide(path);
    // SAFETY: the objects are the shell's own, and `path` ends with a zero.
    with_com(|| unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.cast::<IPersistFile>()?.Load(PCWSTR(path.as_ptr()), STGM_READ)?;
        let mut leads_to = [0_u16; 1024];
        link.GetPath(&mut leads_to, std::ptr::null_mut(), 0)?;
        let end = leads_to.iter().position(|unit| *unit == 0).unwrap_or(leads_to.len());
        let identity = link.cast::<IPropertyStore>().and_then(|store| store.GetValue(&APP_USER_MODEL_ID));
        let identity = identity.ok().filter(|identity| !identity.is_empty()).map(|identity| identity.to_string());
        Ok((PathBuf::from(OsString::from_wide(&leads_to[..end])), identity))
    })
    .map_err(|error: windows::core::Error| error.into())
}

#[cfg(test)]
mod tests {
    use super::{LPARAM, Program, System as _, ThisSystem, WM_CLOSE, WPARAM};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use windows::Win32::Foundation::{HWND, LRESULT};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, RegisterClassW, WINDOW_EX_STYLE, WNDCLASSW, WS_POPUP,
        WS_VISIBLE,
    };
    use windows::core::{PCWSTR, w};

    static ASKED: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "system" fn counts(window: HWND, message: u32, wide: WPARAM, long: LPARAM) -> LRESULT {
        if message == WM_CLOSE {
            ASKED.fetch_add(1, Ordering::Relaxed);
            return LRESULT(0);
        }
        // SAFETY: as the system has called this.
        unsafe { DefWindowProcW(window, message, wide, long) }
    }

    fn window(class: PCWSTR, style: windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE) -> HWND {
        let of_class = WNDCLASSW { lpfnWndProc: Some(counts), lpszClassName: class, ..WNDCLASSW::default() };
        // SAFETY: the class has a name that ends with a zero, and a procedure that is there for as long as the program.
        unsafe {
            RegisterClassW(&raw const of_class);
            CreateWindowExW(WINDOW_EX_STYLE(0), class, w!("Coy"), style, 0, 0, 10, 10, None, None, None, None).unwrap()
        }
    }

    /// How often the windows of this program were asked to close.
    fn asked() -> usize {
        ThisSystem.close(&Program { id: std::process::id(), path: "coy-desktop.exe".into() });
        let mut message = MSG::default();
        // SAFETY: the messages of this thread, whose windows are made here.
        while unsafe { PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            // SAFETY: as above.
            unsafe { DispatchMessageW(&raw const message) };
        }
        ASKED.swap(0, Ordering::Relaxed)
    }

    #[test]
    fn a_coy_that_waits_in_the_tray_is_asked_by_the_window_of_its_icon() {
        let first = window(w!("Coy tests"), WS_POPUP | WS_VISIBLE);
        assert_eq!(asked(), 1, "one that has no icon, by each window that somebody sees");
        let icon = window(w!("Coy.Tray"), WS_POPUP);
        assert_eq!(asked(), 1, "closing the others would only have it wait");
        for window in [first, icon] {
            // SAFETY: a window of this thread.
            unsafe { DestroyWindow(window) }.unwrap();
        }
        assert_eq!(asked(), 0);
    }
}
