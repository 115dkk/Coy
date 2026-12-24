//! What `std::fs` has no call for: taking a free name, the room that is left, and which file a handle is of.

use std::io;
use std::path::Path;

use crate::file::File;
use crate::file::OpenOptions;
use crate::proof::ReadProof;
use crate::proof::WriteProof;

/// Which file a handle is of. Two handles with equal identities are of one file, whatever its names are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    /// The volume. Its number may be another after a restart of the system.
    pub volume: u64,
    /// The file's number on its volume.
    pub file: u128,
}

impl File {
    /// Which file this is.
    pub fn identity<P: ReadProof>(&self, _proof: &P) -> io::Result<Identity> {
        system::identity(self.as_std())
    }

    /// Reads from `at` without a seek; how many bytes it was, none at the end of the file.
    pub fn read_at<P: ReadProof>(&self, _proof: &P, at: u64, into: &mut [u8]) -> io::Result<usize> {
        #[cfg(unix)]
        {
            std::os::unix::fs::FileExt::read_at(self.as_std(), into, at)
        }
        #[cfg(windows)]
        {
            std::os::windows::fs::FileExt::seek_read(self.as_std(), into, at)
        }
    }

    /// Writes all of `bytes` from `at` on, without a seek. After an error some of them may be written.
    pub fn write_all_at<P: WriteProof>(&self, _proof: &P, at: u64, bytes: &[u8]) -> io::Result<()> {
        #[cfg(unix)]
        {
            std::os::unix::fs::FileExt::write_all_at(self.as_std(), bytes, at)
        }
        #[cfg(windows)]
        {
            let mut written = 0;
            while written < bytes.len() {
                match std::os::windows::fs::FileExt::seek_write(self.as_std(), &bytes[written..], at + written as u64) {
                    Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                    Ok(more) => written += more,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(error) => return Err(error),
                }
            }
            Ok(())
        }
    }
}

impl OpenOptions {
    /// Opens the regular file that stands at `path` itself. A link there is not followed: it is [`io::ErrorKind::InvalidInput`],
    /// as is a pipe and whatever else is no file. Windows refuses a folder with [`io::ErrorKind::PermissionDenied`].
    pub fn open_regular<P: WriteProof>(&self, proof: &P, path: impl AsRef<Path>) -> io::Result<File> {
        let no_file = || io::Error::new(io::ErrorKind::InvalidInput, "what stands there is not a regular file");
        let mut options = self.clone();
        // Without `O_NONBLOCK` the open of a pipe waits for its other end.
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        #[cfg(windows)]
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
        let file = options.open(proof, path);
        #[cfg(unix)]
        let file = file.map_err(|error| if matches!(error.raw_os_error(), Some(libc::ELOOP | libc::EISDIR | libc::ENXIO)) { no_file() } else { error });
        let file = file?;
        if file.metadata(proof)?.is_file() { Ok(file) } else { Err(no_file()) }
    }
}

/// Gives `from` the name `to` in the same folder, never in the place of what stands there: then it is
/// [`io::ErrorKind::AlreadyExists`], also when the name was taken in this very moment.
pub fn rename_new<P: WriteProof>(_proof: &P, from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    system::rename_new(from.as_ref(), to.as_ref())
}

/// The volume that holds a folder, as it is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Volume {
    /// As in [`Identity`].
    pub number: u64,
    /// The bytes this user may still write there.
    pub free: u64,
    /// All the bytes that are this user's to have there. Some drives of a network say 0, and nothing true of `free` either.
    pub size: u64,
}

/// The volume that holds the folder `path`.
pub fn volume<P: ReadProof>(_proof: &P, path: impl AsRef<Path>) -> io::Result<Volume> {
    system::volume(path.as_ref())
}

#[cfg(unix)]
mod system {
    use std::ffi::CString;
    use std::io;
    use std::os::unix::ffi::OsStrExt as _;
    use std::os::unix::fs::MetadataExt as _;
    use std::path::Path;

    use super::Identity;
    use super::Volume;

    pub(super) fn identity(file: &std::fs::File) -> io::Result<Identity> {
        let metadata = file.metadata()?;
        Ok(Identity { volume: metadata.dev(), file: metadata.ino().into() })
    }

    fn c_path(path: &Path) -> io::Result<CString> {
        Ok(CString::new(path.as_os_str().as_bytes())?)
    }

    pub(super) fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
        match exclusive(&c_path(from)?, &c_path(to)?) {
            // Old kernels, and file systems of a network, do not know the flag.
            Err(error) if matches!(error.raw_os_error(), Some(libc::ENOSYS | libc::EINVAL | libc::ENOTSUP)) => link_new(from, to),
            renamed => renamed,
        }
    }

    #[cfg(target_os = "linux")]
    fn exclusive(from: &CString, to: &CString) -> io::Result<()> {
        // SAFETY: both paths end in a NUL and live through the call.
        let renamed = unsafe { libc::syscall(libc::SYS_renameat2, libc::AT_FDCWD, from.as_ptr(), libc::AT_FDCWD, to.as_ptr(), libc::RENAME_NOREPLACE) };
        if renamed == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }

    #[cfg(target_os = "macos")]
    fn exclusive(from: &CString, to: &CString) -> io::Result<()> {
        // SAFETY: both paths end in a NUL and live through the call.
        let renamed = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
        if renamed == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    fn exclusive(_from: &CString, _to: &CString) -> io::Result<()> {
        Err(io::Error::from_raw_os_error(libc::ENOSYS))
    }

    /// A second name is never given in the place of another either. Between the two steps the file has both.
    pub(super) fn link_new(from: &Path, to: &Path) -> io::Result<()> {
        std::fs::hard_link(from, to)?;
        std::fs::remove_file(from)
    }

    pub(super) fn volume(path: &Path) -> io::Result<Volume> {
        let number = std::fs::metadata(path)?.dev();
        let path = c_path(path)?;
        let mut room = std::mem::MaybeUninit::<libc::statvfs>::uninit();
        // SAFETY: the path ends in a NUL, and `room` has the size the call fills.
        if unsafe { libc::statvfs(path.as_ptr(), room.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the call succeeded, so it has filled `room`.
        let room = unsafe { room.assume_init() };
        #[allow(clippy::unnecessary_cast, reason = "macOS counts the blocks in 32 bits")]
        let (free, size) = (room.f_bavail as u64, room.f_blocks as u64);
        #[allow(clippy::unnecessary_cast, reason = "the size of a block is another type on each system")]
        let block = room.f_frsize as u64;
        Ok(Volume { number, free: free.saturating_mul(block), size: size.saturating_mul(block) })
    }
}

#[cfg(windows)]
mod system {
    use std::ffi::OsString;
    use std::io;
    use std::os::windows::ffi::OsStrExt as _;
    use std::os::windows::fs::OpenOptionsExt as _;
    use std::os::windows::io::AsRawHandle as _;
    use std::path::Path;

    use windows_sys::Win32::Storage::FileSystem::BY_HANDLE_FILE_INFORMATION;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS;
    use windows_sys::Win32::Storage::FileSystem::FILE_ID_INFO;
    use windows_sys::Win32::Storage::FileSystem::FileIdInfo;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows_sys::Win32::Storage::FileSystem::GetFileInformationByHandle;
    use windows_sys::Win32::Storage::FileSystem::GetFileInformationByHandleEx;
    use windows_sys::Win32::Storage::FileSystem::MOVEFILE_WRITE_THROUGH;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;

    use super::Identity;
    use super::Volume;

    pub(super) fn identity(file: &std::fs::File) -> io::Result<Identity> {
        let mut id = FILE_ID_INFO::default();
        let size = u32::try_from(size_of::<FILE_ID_INFO>()).expect("a small struct");
        // SAFETY: the handle is open, and `id` has the size the call is told.
        if unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), FileIdInfo, (&raw mut id).cast(), size) } != 0 {
            return Ok(Identity { volume: id.VolumeSerialNumber, file: u128::from_le_bytes(id.FileId.Identifier) });
        }
        // FAT and some network drives have only the older number.
        let mut old = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the handle is open, and `old` is what the call fills.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &raw mut old) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let file = u64::from(old.nFileIndexHigh) << 32 | u64::from(old.nFileIndexLow);
        Ok(Identity { volume: old.dwVolumeSerialNumber.into(), file: file.into() })
    }

    /// `path` whole and in the form that has no limit of 260 characters, as `std` hands it over.
    fn wide(path: &Path) -> io::Result<Vec<u16>> {
        let path = std::path::absolute(path)?.into_os_string();
        let text = path.to_string_lossy();
        let (prefix, skip) = match () {
            () if text.starts_with(r"\\?\") || text.starts_with(r"\\.\") => ("", 0),
            () if text.starts_with(r"\\") => (r"\\?\UNC\", 2),
            () => (r"\\?\", 0),
        };
        let mut wide: Vec<u16> = OsString::from(prefix).encode_wide().chain(path.encode_wide().skip(skip)).collect();
        if wide.contains(&0) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "a NUL in a path"));
        }
        wide.push(0);
        Ok(wide)
    }

    pub(super) fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
        let (from, to) = (wide(from)?, wide(to)?);
        // Without MOVEFILE_REPLACE_EXISTING a name that is taken is an error.
        // SAFETY: both paths end in a NUL and live through the call.
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }

    pub(super) fn volume(path: &Path) -> io::Result<Volume> {
        // The flag opens a folder, and no right is needed to ask what it is.
        let folder = std::fs::OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path)?;
        let number = identity(&folder)?.volume;
        let path = wide(path)?;
        let (mut free, mut size) = (0, 0);
        // SAFETY: the path ends in a NUL, the call fills `free` and `size`, and the last may be missing.
        if unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &raw mut free, &raw mut size, std::ptr::null_mut()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Volume { number, free, size })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Unlaned;

    #[test]
    fn a_new_name_is_never_taken_from_another_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = |name: &str| folder.path().join(name);
        let renames: &[fn(&Path, &Path) -> io::Result<()>] = &[
            system::rename_new,
            #[cfg(unix)]
            system::link_new,
        ];
        for rename in renames {
            crate::write(&Unlaned, path("from"), "new").unwrap();
            crate::write(&Unlaned, path("taken"), "old").unwrap();
            assert_eq!(rename(&path("from"), &path("taken")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
            crate::create_dir(&Unlaned, path("folder")).unwrap();
            assert_eq!(rename(&path("from"), &path("folder")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
            assert_eq!(crate::read(&Unlaned, path("taken")).unwrap(), b"old");
            rename(&path("from"), &path("free")).unwrap();
            assert_eq!(crate::read(&Unlaned, path("free")).unwrap(), b"new");
            assert!(!crate::exists(&Unlaned, path("from")).unwrap());
            for name in ["taken", "free"] {
                crate::remove_file(&Unlaned, path(name)).unwrap();
            }
            crate::remove_dir(&Unlaned, path("folder")).unwrap();
        }
    }

    #[test]
    fn an_identity_goes_with_the_file_and_not_with_the_name() {
        let folder = tempfile::tempdir().unwrap();
        let path = |name: &str| folder.path().join(name);
        crate::write(&Unlaned, path("a"), "").unwrap();
        crate::write(&Unlaned, path("b"), "").unwrap();
        let of = |name: &str| File::open(&Unlaned, path(name)).unwrap().identity(&Unlaned).unwrap();
        let (a, b) = (of("a"), of("b"));
        assert_ne!(a, b);
        assert_eq!(a.volume, b.volume);
        crate::rename(&Unlaned, path("a"), path("c")).unwrap();
        crate::write(&Unlaned, path("a"), "").unwrap();
        assert_eq!(of("c"), a);
        assert_ne!(of("a"), a);
    }

    #[test]
    fn bytes_go_where_they_belong_without_a_seek() {
        let folder = tempfile::tempdir().unwrap();
        let file = OpenOptions::new().read(true).write(true).create(true).open_regular(&Unlaned, folder.path().join("a")).unwrap();
        file.write_all_at(&Unlaned, 3, b"def").unwrap();
        file.write_all_at(&Unlaned, 0, b"abc").unwrap();
        let mut read = [0; 8];
        assert_eq!(file.read_at(&Unlaned, 1, &mut read).unwrap(), 5);
        assert_eq!(&read[..5], b"bcdef");
        assert_eq!(file.read_at(&Unlaned, 6, &mut read).unwrap(), 0);
    }

    #[test]
    fn there_is_room_in_a_folder_and_none_where_there_is_no_folder() {
        let folder = tempfile::tempdir().unwrap();
        let there = volume(&Unlaned, folder.path()).unwrap();
        assert!(0 < there.free && there.free <= there.size, "{there:?}");
        crate::write(&Unlaned, folder.path().join("a"), "").unwrap();
        assert_eq!(there.number, File::open(&Unlaned, folder.path().join("a")).unwrap().identity(&Unlaned).unwrap().volume);
        assert!(volume(&Unlaned, folder.path().join("missing")).is_err());
    }

    #[test]
    fn only_a_regular_file_is_opened_as_one() {
        let folder = tempfile::tempdir().unwrap();
        let path = |name: &str| folder.path().join(name);
        crate::write(&Unlaned, path("file"), "x").unwrap();
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true);
        assert!(options.open_regular(&Unlaned, path("file")).is_ok());
        assert!(options.open_regular(&Unlaned, folder.path()).is_err());
        #[cfg(unix)]
        {
            crate::symlink_file(&Unlaned, path("file"), path("link")).unwrap();
            crate::symlink_file(&Unlaned, path("missing"), path("dangling")).unwrap();
            let pipe = std::ffi::CString::new(path("pipe").to_str().unwrap()).unwrap();
            // SAFETY: the path ends in a NUL.
            assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
            for name in ["link", "dangling", "pipe"] {
                for options in [&options, OpenOptions::new().read(true)] {
                    assert_eq!(options.open_regular(&Unlaned, path(name)).unwrap_err().kind(), io::ErrorKind::InvalidInput, "{name}");
                }
            }
            assert!(!crate::exists(&Unlaned, path("missing")).unwrap(), "nothing was made behind a link");
        }
    }
}
