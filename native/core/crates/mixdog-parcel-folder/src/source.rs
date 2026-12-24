//! A file that is sent.

use std::io;
use std::path::Path;
use std::time::SystemTime;

use mixdog_fsio::File;
use mixdog_fsio::OpenOptions;
use mixdog_fsio::Unlaned;
use mixdog_parcel::Facts;
use mixdog_parcel::Source;
use mixdog_parcel::Stamp;

/// A regular file. It stays the one that was opened: a program that saves by putting a new file in its place does not disturb
/// the transfer, and the next [`open`](Self::open) finds another stamp.
pub struct FileSource {
    file: File,
}

impl FileSource {
    /// Opens `path`, and what it leads to when it is a link. What is no regular file is an error.
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        // Some virtual drives of Windows cannot say where a path leads. The path itself is good enough there.
        let real = mixdog_fsio::canonicalize(&Unlaned, &path).unwrap_or_else(|_| path.as_ref().to_path_buf());
        Ok(Self { file: OpenOptions::new().read(true).open_regular(&Unlaned, real)? })
    }
}

impl Source for FileSource {
    /// The stamp is the size, the time of the last write in nanoseconds and the file's number on its volume. The volume is left
    /// out: Linux numbers some of them anew at every start, and a transfer has to go on after one.
    fn facts(&mut self) -> io::Result<Facts> {
        let metadata = self.file.metadata(&Unlaned)?;
        let (size, written) = (metadata.len(), metadata.modified()?);
        let nanoseconds = match written.duration_since(SystemTime::UNIX_EPOCH) {
            Ok(since) => format!("{}", since.as_nanos()),
            Err(before) => format!("-{}", before.duration().as_nanos()),
        };
        let file = self.file.identity(&Unlaned)?.file;
        let stamp = Stamp::new(format!("{size}.{nanoseconds}.{file:x}")).expect("three numbers are short");
        Ok(Facts { size, stamp })
    }

    fn read_at(&mut self, at: u64, into: &mut [u8]) -> io::Result<usize> {
        self.file.read_at(&Unlaned, at, into)
    }
}
