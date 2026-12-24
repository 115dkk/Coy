//! How much of a disk files from elsewhere may take.

/// The reserve of a large volume.
const RESERVE: u64 = 1024 * 1024 * 1024;

/// A volume that files are received on, in the words of its system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Volume {
    /// Tells it from the other volumes of this computer, for as long as the program runs.
    pub number: u64,
    /// The bytes that may still be written.
    pub free: u64,
    /// All its bytes.
    pub size: u64,
}

impl Volume {
    /// The bytes a file may take. The smaller of 1 GiB and a twentieth of the volume stays free, whoever sends: a system whose disk is
    /// full does not only miss the file. `promised` is what the other files that were agreed to still need here.
    pub fn room(&self, promised: u64) -> u64 {
        let reserve = RESERVE.min(self.size / 20);
        self.free.saturating_sub(reserve).saturating_sub(promised)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disk_is_never_filled() {
        const GIB: u64 = 1024 * 1024 * 1024;
        let room = |free, size, promised| Volume { number: 1, free, size }.room(promised);
        assert_eq!(room(100 * GIB, 500 * GIB, 0), 99 * GIB);
        assert_eq!(room(100 * GIB, 500 * GIB, 60 * GIB), 39 * GIB);
        // A twentieth of a small one.
        assert_eq!(room(8 * GIB, 10 * GIB, 0), 8 * GIB - GIB / 2);
        assert_eq!((room(GIB, 500 * GIB, 0), room(0, 500 * GIB, 1), room(3 * GIB, 500 * GIB, u64::MAX)), (0, 0, 0));
    }
}
