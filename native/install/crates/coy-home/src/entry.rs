//! The version that Windows shows for Coy under "Installed apps". The setup writes the entry, and Coy changes its version without it, so whoever
//! arrives puts it right. Programs that ask Windows what is there and whether something newer is, as winget does, go by it.
use std::io;
use std::os::windows::ffi::OsStrExt as _;
use std::path::Path;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegGetValueW, RegSetKeyValueW};

/// Has the entry show `version`, if there is one and it is that of the home in `root`.
pub fn shows(entry: &str, root: &Path, version: &semver::Version) -> io::Result<()> {
    let version = version.to_string();
    let is_here = read(entry, "InstallLocation").is_some_and(|folder| match (Path::new(&folder).canonicalize(), root.canonicalize()) {
        (Ok(folder), Ok(root)) => folder == root,
        _ => false,
    });
    if !is_here || read(entry, "DisplayVersion").as_ref() == Some(&version) {
        return Ok(());
    }
    write(entry, "DisplayVersion", &version)
}

pub(crate) fn write(entry: &str, name: &str, text: &str) -> io::Result<()> {
    let (entry, name, text) = (wide(entry), wide(name), wide(text));
    let bytes = size_of_val(&text[..]) as u32;
    // SAFETY: the names and the text end with a zero, and `bytes` is the size of the text with it.
    match unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, entry.as_ptr(), name.as_ptr(), REG_SZ, text.as_ptr().cast(), bytes) } {
        ERROR_SUCCESS => Ok(()),
        error => Err(io::Error::from_raw_os_error(error as i32)),
    }
}

pub(crate) fn read(entry: &str, name: &str) -> Option<String> {
    let (entry, name) = (wide(entry), wide(name));
    // As long as any path can be.
    let mut text = vec![0_u16; 32 * 1024];
    let mut bytes = size_of_val(&text[..]) as u32;
    // SAFETY: the names end with a zero, and `bytes` is how much `text` has room for. What comes back ends with a zero whatever is stored.
    let read =
        unsafe { RegGetValueW(HKEY_CURRENT_USER, entry.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), text.as_mut_ptr().cast(), &mut bytes) };
    if read != ERROR_SUCCESS {
        return None;
    }
    text.truncate((bytes as usize / size_of::<u16>()).saturating_sub(1));
    String::from_utf16(&text).ok()
}

pub(crate) fn wide(text: &str) -> Vec<u16> {
    Path::new(text).as_os_str().encode_wide().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Registry::RegDeleteTreeW;

    #[test]
    fn the_entry_of_this_home_shows_the_version_that_arrived() {
        let entry = format!(r"Software\Coy tests\home-{}", std::process::id());
        let (root, version) = (std::env::temp_dir(), semver::Version::new(0, 2, 0));
        shows(&entry, &root, &version).unwrap();
        assert_eq!(read(&entry, "DisplayVersion"), None, "nobody makes an entry but the setup");
        write(&entry, "InstallLocation", &root.join("elsewhere").display().to_string()).unwrap();
        write(&entry, "DisplayVersion", "0.1.0").unwrap();
        shows(&entry, &root, &version).unwrap();
        assert_eq!(read(&entry, "DisplayVersion").as_deref(), Some("0.1.0"), "it is that of another Coy");
        write(&entry, "InstallLocation", &root.display().to_string()).unwrap();
        shows(&entry, &root, &version).unwrap();
        assert_eq!(read(&entry, "DisplayVersion").as_deref(), Some("0.2.0"));
        let entry = wide(&entry);
        // SAFETY: the name ends with a zero.
        assert_eq!(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, entry.as_ptr()) }, ERROR_SUCCESS);
    }
}
