//! An archive whose bytes are known to be the ones that were proven, also while it is unpacked.
use crate::{Error, Proven, Stop, step};
use sigstore_verify::crypto::{Sha256Hasher, sha256};
use sigstore_verify::types::Sha256Hash;
use std::fs::File;
use std::io::{self, ErrorKind, Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// So much is read at a time, and is in memory while it is unpacked.
const BLOCK: usize = 1 << 20;

/// An archive that has been compared with its proof. A file on the disk can be changed after that, so this remembers a digest of each piece of
/// what it compared, and gives nothing away that is not the same when it is read again.
#[derive(Debug)]
pub struct Archive {
    proven: Proven,
    file: File,
    size: u64,
    blocks: Vec<Sha256Hash>,
    at: u64,
    /// The piece that was read last, and which one it is.
    block: Vec<u8>,
    which: Option<u64>,
    lost: Arc<AtomicBool>,
}

impl Archive {
    /// Reads all of `file` and compares it with what was proven. `seen` hears how many bytes are through.
    pub fn compare(proven: Proven, mut file: File, stop: &Stop, seen: &mut dyn FnMut(u64)) -> Result<Self, Error> {
        let mut all = Sha256Hasher::new();
        let (mut blocks, mut size, mut block) = (Vec::new(), 0, Vec::with_capacity(BLOCK));
        let mut next = |block: &mut Vec<u8>, at| {
            read_block(&mut file, at, block).map_err(|error| {
                log::warn!("the archive of {} cannot be read: {error}", proven.version);
                Error::Damaged
            })
        };
        loop {
            stop.check()?;
            next(&mut block, size)?;
            if block.is_empty() {
                break;
            }
            all.update(&block);
            blocks.push(sha256(&block));
            size += block.len() as u64;
            seen(size);
        }
        if all.finalize() != proven.sha256 {
            log::warn!("the archive of {} is not the one that was proven", proven.version);
            return Err(Error::Damaged);
        }
        step("compared");
        Ok(Self { proven, file, size, blocks, at: 0, block, which: None, lost: Arc::default() })
    }

    pub fn proven(&self) -> &Proven {
        &self.proven
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    /// Says afterwards whether the file could not be read again as it was. Zip and tar make errors of their own of it.
    pub(crate) fn lost(&self) -> Arc<AtomicBool> {
        self.lost.clone()
    }

    /// Reads a piece again, and it is the same.
    fn again(&mut self, which: u64) -> io::Result<()> {
        self.which = None;
        read_block(&mut self.file, which * BLOCK as u64, &mut self.block)?;
        if sha256(&self.block) != self.blocks[which as usize] {
            return Err(io::Error::new(ErrorKind::InvalidData, "the archive was changed after it was compared with its proof"));
        }
        self.which = Some(which);
        Ok(())
    }
}

/// Up to a block of the file from `at` on, and nothing at its end.
fn read_block(file: &mut File, at: u64, block: &mut Vec<u8>) -> io::Result<()> {
    block.clear();
    file.seek(SeekFrom::Start(at))?;
    file.take(BLOCK as u64).read_to_end(block).map(drop)
}

impl Read for Archive {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.at >= self.size {
            return Ok(0);
        }
        let which = self.at / BLOCK as u64;
        if self.which != Some(which) {
            self.again(which).inspect_err(|_| self.lost.store(true, Ordering::Relaxed))?;
        }
        let rest = &self.block[(self.at % BLOCK as u64) as usize..];
        let read = rest.len().min(into.len());
        into[..read].copy_from_slice(&rest[..read]);
        self.at += read as u64;
        Ok(read)
    }
}

impl Seek for Archive {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let to = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.size.checked_add_signed(by),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
        };
        self.at = to.ok_or(ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}
