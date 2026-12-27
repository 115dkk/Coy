//! For tests that deny themselves a file. A process with the backup and the restore privilege switched on in its token passes a deny entry
//! wherever a file is opened with `FILE_FLAG_BACKUP_SEMANTICS`. Git Bash switches both on for an administrator, and whatever it starts has
//! them too: so it is in CI.

use std::io::Error;
use std::ptr::null;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Foundation::LUID;
use windows_sys::Win32::Security::AdjustTokenPrivileges;
use windows_sys::Win32::Security::LUID_AND_ATTRIBUTES;
use windows_sys::Win32::Security::LookupPrivilegeValueW;
use windows_sys::Win32::Security::TOKEN_ADJUST_PRIVILEGES;
use windows_sys::Win32::Security::TOKEN_PRIVILEGES;
use windows_sys::Win32::System::Threading::GetCurrentProcess;
use windows_sys::Win32::System::Threading::OpenProcessToken;

/// Switches both off for this process. Nextest gives each test one of its own.
pub fn without_backup_privileges() {
    let mut token: HANDLE = null_mut();
    // SAFETY: every pointer is to a local that outlives its call, the names end with a NUL, and the token is closed once it is changed.
    unsafe {
        assert!(OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &mut token) != 0, "{}", Error::last_os_error());
        for name in ["SeBackupPrivilege\0", "SeRestorePrivilege\0"] {
            let name: Vec<u16> = name.encode_utf16().collect();
            let mut id = LUID { LowPart: 0, HighPart: 0 };
            assert!(LookupPrivilegeValueW(null(), name.as_ptr(), &mut id) != 0, "{}", Error::last_os_error());
            let off = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: id, Attributes: 0 }] };
            // It succeeds too for a privilege that the token does not have.
            assert!(AdjustTokenPrivileges(token, 0, &off, 0, null_mut(), null_mut()) != 0, "{}", Error::last_os_error());
        }
        CloseHandle(token);
    }
}
