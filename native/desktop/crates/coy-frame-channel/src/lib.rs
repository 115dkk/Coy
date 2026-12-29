//! One writer and one reader per file, in a folder that both know by themselves. Do not
//! truncate, edit, or reuse a live region outside this protocol.
//!
//! The writer may be an engine that a page has taken over (docs/adr/0029), so the reader
//! believes nothing that it finds: it opens a plain file of a name that can lead nowhere
//! else, reads each number once and judges what it has read. A writer that breaks the
//! protocol can show a torn image and no more. That it cannot make the file shorter,
//! which would end the reader, is for its fence to see to; `create` does without.
mod input;
mod region;

pub use input::InputEvent;
use region::{Layout, NONE, Region, SLOTS};
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::{Acquire, Release, SeqCst};
use std::{fmt, io};

pub const LAYOUT_VERSION: u32 = 1;

#[derive(Debug)]
pub enum ChannelError {
    BadName(String),
    Io(io::Error),
    BadLayout(String),
    TooLarge { width: u32, height: u32 },
}

impl fmt::Display for ChannelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadName(name) => write!(f, "invalid frame channel name: {name:?}"),
            Self::Io(err) => err.fmt(f),
            Self::BadLayout(reason) => write!(f, "invalid frame channel: {reason}"),
            Self::TooLarge { width, height } => write!(f, "frame dimensions out of range: {width}x{height}"),
        }
    }
}

impl std::error::Error for ChannelError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<io::Error> for ChannelError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

/// All zeroes indicate the entire image changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Damage {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// A published frame, borrowed until the next mutable call on the reader.
pub struct Frame<'a> {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub seq: u64,
    pub produced_at_micros: u64,
    pub damage: Damage,
    pub bgra: &'a [u8],
}

/// The longest name. An engine's is `engine-`, the number of its process and 32 digits.
const LONGEST_NAME: usize = 64;

fn path(folder: &Path, name: &str) -> Result<PathBuf, ChannelError> {
    if name.is_empty() || name.len() > LONGEST_NAME || !name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')) {
        return Err(ChannelError::BadName(name.chars().take(LONGEST_NAME).collect()));
    }
    Ok(folder.join(format!("coy-frames-{name}")))
}

/// Opens the file that a writer has made there. It may have put something else into its place: a link to a file of the person's, or a pipe that
/// never opens.
fn open(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NOFOLLOW | libc::O_NONBLOCK);
    #[cfg(windows)]
    // FILE_FLAG_OPEN_REPARSE_POINT: the link itself and not where it leads.
    std::os::windows::fs::OpenOptionsExt::custom_flags(&mut options, 0x0020_0000);
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "the frames are no file"));
    }
    Ok(file)
}

#[cfg(unix)]
fn unlink(path: &Path, original: &std::fs::Metadata) {
    use std::os::unix::fs::MetadataExt;
    // If a viewer unlinked us and another writer started, leave it alone.
    if let Ok(current) = std::fs::symlink_metadata(path)
        && (current.dev(), current.ino()) == (original.dev(), original.ino())
    {
        let _ = std::fs::remove_file(path);
    }
}

struct Pending {
    slot: u32,
    width: u32,
    height: u32,
}

pub struct FrameWriter {
    #[cfg(unix)]
    backing: (PathBuf, std::fs::Metadata),
    region: Region,
    pending: Option<Pending>,
    seq: u64,
}

impl FrameWriter {
    /// The folder has to be there, and the reader has to know it.
    pub fn create(folder: &Path, name: &str, max_width: u32, max_height: u32) -> Result<Self, ChannelError> {
        let path = path(folder, name)?;
        let layout = Layout::new(max_width, max_height)?;
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_FLAG_DELETE_ON_CLOSE: memmap2 retains a duplicate handle.
            // std opens both ends with FILE_SHARE_DELETE; Windows finishes
            // cleanup when the last mapped view/handle closes.
            // FILE_ATTRIBUTE_TEMPORARY: the system keeps the pages in memory and
            // does not write every frame to the disk.
            options.custom_flags(0x0400_0000).attributes(0x100);
        }
        let file = options.open(&path)?;
        #[cfg(unix)]
        let original = file.metadata()?;
        let region = Region::init(&file, layout);
        #[cfg(unix)]
        if region.is_err() {
            unlink(&path, &original);
        }
        Ok(Self {
            #[cfg(unix)]
            backing: (path, original),
            region: region?,
            pending: None,
            seq: 0,
        })
    }

    /// The next tightly packed BGRA image. Fill all pixels (alpha 255).
    pub fn frame_buffer(&mut self, width: u32, height: u32) -> Result<&mut [u8], ChannelError> {
        let len = self.region.layout.pixel_len(width, height)?;
        let header = self.region.control();
        let latest = u64::from_le(header.latest.load(SeqCst));
        let held = u32::from_le(header.holding.load(SeqCst));
        let slot = (0..SLOTS).find(|&s| (latest == 0 || s != latest as u8 as u32) && s != held).expect("of the slots two at most are taken");
        self.pending = Some(Pending { slot, width, height });
        // SAFETY: only this writer can publish. A new pin on this non-latest
        // slot must fail its recheck; a previously validated pin would be seen
        // above (see latest). No publish can overlap the mutable borrow.
        Ok(unsafe { self.region.buffer(slot, len) })
    }

    /// Publish the last buffer, returning its sequence number starting at 1.
    pub fn publish(&mut self, damage: Damage) -> Result<u64, ChannelError> {
        let Pending { slot, width, height } = self.pending.take().ok_or_else(|| ChannelError::BadLayout("publish without frame_buffer".into()))?;
        if self.seq == u64::MAX >> 8 {
            return Err(ChannelError::BadLayout("frame sequence exhausted".into()));
        }
        self.seq += 1;
        let now = self.now_micros();
        // SAFETY: still exclusive from frame_buffer; latest has not changed.
        unsafe { self.region.write_metadata(slot, width, height, self.seq, now, damage) };
        let header = self.region.control();
        header.alive.store(now.to_le(), Release);
        header.latest.store(((self.seq << 8) | u64::from(slot)).to_le(), SeqCst);
        Ok(self.seq)
    }

    /// The writer may inspect its own publication without taking the desktop's one reader slot.
    pub fn published(&self) -> Option<Frame<'_>> {
        let latest = u64::from_le(self.region.control().latest.load(SeqCst));
        let slot = latest as u8 as u32;
        if self.seq == 0 || latest >> 8 != self.seq || slot >= SLOTS {
            return None;
        }
        // SAFETY: only this writer can replace the latest frame. The borrow prevents a write until the caller is done.
        unsafe { self.region.frame(slot, self.seq) }
    }

    /// Call at least every 500 ms when not publishing.
    pub fn heartbeat(&mut self) {
        self.region.control().alive.store(self.now_micros().to_le(), Release);
    }

    /// Pending input in FIFO order.
    pub fn drain_input(&mut self) -> Vec<InputEvent> {
        self.region.drain()
    }

    pub fn dropped_input(&self) -> u64 {
        u64::from_le(self.region.control().dropped.load(Acquire))
    }

    pub fn now_micros(&self) -> u64 {
        self.region.now()
    }
}

impl Drop for FrameWriter {
    fn drop(&mut self) {
        #[cfg(unix)]
        unlink(&self.backing.0, &self.backing.1);
        // On Windows the mapping's delete-on-close handle drops with region.
    }
}

pub struct FrameReader {
    region: Region,
    last: u64,
    // The exclusive file lock enforces one reader (and one input producer),
    // including across processes. The writer operates only on mapped memory.
    _lock: Lock,
}

/// The lock of a file, given back when this goes. To close the file is not enough: a program that is being started has a copy of the handle until
/// it runs, and the lock would stay with that copy.
struct Lock(File);

impl Lock {
    fn of(file: File) -> io::Result<Self> {
        file.try_lock()?;
        Ok(Self(file))
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

impl FrameReader {
    pub fn open(folder: &Path, name: &str) -> Result<Self, ChannelError> {
        let lock = Lock::of(open(&path(folder, name)?)?)?;
        let region = Region::open(&lock.0)?;
        // No previous reader is alive. Discard any pin left by a crashed peer.
        region.control().holding.store(NONE, SeqCst);
        Ok(Self { region, last: 0, _lock: lock })
    }

    /// Return the newest publication once, skipping superseded frames.
    pub fn latest(&mut self) -> Option<Frame<'_>> {
        let header = self.region.control();
        // A Frame contains a plain slice which can outlive the Frame itself;
        // only the next &mut self (or reader drop) proves that borrow ended.
        header.holding.store(NONE, SeqCst);
        loop {
            // SeqCst includes release publication/acquire consumption. We also
            // need a total order across latest AND holding: with just acquire/
            // release, both sides could miss each other's store (store buffering).
            let latest = u64::from_le(header.latest.load(SeqCst));
            let seq = latest >> 8;
            let slot = latest as u8 as u32;
            if seq <= self.last || slot >= SLOTS {
                return None;
            }
            header.holding.store(slot.to_le(), SeqCst);
            if u64::from_le(header.latest.load(SeqCst)) == latest {
                // SAFETY: if the writer superseded this slot before the recheck
                // we retry (seq prevents ABA). Otherwise its subsequent scan
                // must see our pin or a later release after the borrow ends.
                let frame = unsafe { self.region.frame(slot, seq) };
                if frame.is_some() {
                    self.last = seq;
                } else {
                    header.holding.store(NONE, SeqCst);
                }
                return frame;
            }
            header.holding.store(NONE, SeqCst);
        }
    }

    pub fn send_input(&mut self, event: &InputEvent) -> Result<(), ChannelError> {
        self.region.control().holding.store(NONE, SeqCst);
        self.region.send(event)
    }

    pub fn now_micros(&self) -> u64 {
        self.region.now()
    }

    pub fn writer_silence_micros(&self) -> u64 {
        let alive = u64::from_le(self.region.control().alive.load(Acquire));
        self.now_micros().saturating_sub(alive)
    }
}

impl Drop for FrameReader {
    fn drop(&mut self) {
        self.region.control().holding.store(NONE, SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reader_that_is_gone_makes_room_for_the_next_even_while_a_copy_of_its_handle_lives() {
        let folder = std::env::temp_dir();
        let name = format!("gone-{}", std::process::id());
        let _writer = FrameWriter::create(&folder, &name, 1, 1).unwrap();
        let reader = FrameReader::open(&folder, &name).unwrap();
        let copy = reader._lock.0.try_clone().unwrap();
        assert!(FrameReader::open(&folder, &name).is_err());
        drop(reader);
        FrameReader::open(&folder, &name).unwrap();
        drop(copy);
    }
}
