//! Layout v1. All offsets are bytes. Only the fixed control block is shared
//! continuously; slot metadata, pixels and input records transfer ownership.
use crate::{ChannelError, Damage, Frame, LAYOUT_VERSION};
use memmap2::{MmapMut, MmapRaw};
use std::fs::File;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) const SLOTS: u32 = 3;
pub(crate) const NONE: u32 = u32::MAX;
pub(crate) const CAPACITY: u32 = 1024;
pub(crate) const RECORD_BYTES: usize = 256;
const HEADER: usize = 4096;
const META: usize = 128;
const ALIGN: usize = 64;
const MAGIC: u64 = u64::from_le_bytes(*b"COYFRAME");

// repr(C) fixes the field order. This is the equivalent of AtomicU{32,64}::from_ptr
// at each offset, without constructing individual pointers throughout the channel.
#[repr(C, align(64))]
pub(crate) struct Control {
    magic: AtomicU64,       // 0: readiness flag, published last
    version: AtomicU32,     // 8
    width: AtomicU32,       // 12
    height: AtomicU32,      // 16
    slots: AtomicU32,       // 20
    slot_bytes: AtomicU64,  // 24 (unpadded)
    epoch: AtomicU64,       // 32
    pub alive: AtomicU64,   // 40
    pub latest: AtomicU64,  // 48
    pub holding: AtomicU32, // 56
    pub head: AtomicU32,    // 60: next input write
    pub tail: AtomicU32,    // 64: next input read
    pub dropped: AtomicU64, // 72
}

#[repr(C, align(64))]
struct Metadata {
    width: u32,
    height: u32,
    stride: u32,
    reserved: u32,
    seq: u64,
    produced: u64,
    damage: [u32; 4],
}

const _: () = {
    assert!(size_of::<Control>() == META);
    assert!(std::mem::offset_of!(Control, dropped) == 72);
    assert!(size_of::<Metadata>() == ALIGN);
    assert!(META + SLOTS as usize * ALIGN <= HEADER);
};

pub(crate) struct Layout {
    width: u32,
    height: u32,
    slot_bytes: usize,
    pitch: usize,
    ring: usize,
    pub len: usize,
}

impl Layout {
    pub fn new(width: u32, height: u32) -> Result<Self, ChannelError> {
        let invalid = ChannelError::TooLarge { width, height };
        // Require a representable stride, nonempty image, and a whole mapping
        // that fits pointer arithmetic, even on 32-bit targets.
        let Some(bytes) = width.checked_mul(4).map(|stride| u64::from(stride) * u64::from(height)) else {
            return Err(invalid);
        };
        let fixed = HEADER + CAPACITY as usize * RECORD_BYTES;
        if bytes == 0 || bytes > ((isize::MAX as usize - fixed) / SLOTS as usize - ALIGN) as u64 {
            return Err(invalid);
        }
        let slot_bytes = bytes as usize;
        let pitch = slot_bytes.next_multiple_of(ALIGN);
        let ring = HEADER + SLOTS as usize * pitch;
        Ok(Self { width, height, slot_bytes, pitch, ring, len: ring + CAPACITY as usize * RECORD_BYTES })
    }

    pub fn pixel_len(&self, width: u32, height: u32) -> Result<usize, ChannelError> {
        if width == 0 || height == 0 || width > self.width || height > self.height {
            return Err(ChannelError::TooLarge { width, height });
        }
        Ok(width as usize * 4 * height as usize)
    }
}

pub(crate) fn unix_micros() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_micros() as u64
}

pub(crate) struct Region {
    map: MmapRaw,
    pub layout: Layout,
    epoch: u64,
}

fn map_file(file: &File) -> Result<MmapRaw, ChannelError> {
    if file.metadata()?.len() < HEADER as u64 {
        return Err(ChannelError::BadLayout("short header".into()));
    }
    // SAFETY: create_new, and the whole length before mapping; participants never
    // resize or replace a live file, and an engine that a page has taken over is
    // kept from it by its fence. Immediately take raw ownership so no &[u8] or &mut [u8] ever
    // spans the map while the peer is changing parts of it.
    let map = MmapRaw::from(unsafe { MmapMut::map_mut(file)? });
    if map.len() < HEADER || !map.as_ptr().cast::<Control>().is_aligned() {
        return Err(ChannelError::BadLayout("short or misaligned mapping".into()));
    }
    Ok(map)
}

fn control(map: &MmapRaw) -> &Control {
    // SAFETY: the checked 64-aligned base contains at least HEADER writable
    // bytes. Every bit pattern (including initial zeroes) is valid. All accesses
    // here are atomic with fixed, non-overlapping widths for the map's lifetime.
    unsafe { &*map.as_mut_ptr().cast::<Control>() }
}

impl Region {
    pub fn init(file: &File, layout: Layout) -> Result<Self, ChannelError> {
        let epoch = unix_micros();
        #[cfg(not(unix))]
        file.set_len(layout.len as u64)?;
        // A disk that is full says so to whoever first writes to a part of the file that has no room on it yet, with a signal that ends the
        // program. The reader writes to the header and to the ring, so those two get their room now. The ring is the end of the file, which
        // gives it its length: an engine behind its fence may not set one (docs/adr/0029).
        #[cfg(unix)]
        for (at, len) in [(0, HEADER), (layout.ring, layout.len - layout.ring)] {
            std::os::unix::fs::FileExt::write_all_at(file, &vec![0; len], at as u64)?;
        }
        let map = map_file(file)?;
        let header = control(&map);
        // The new file is zero-filled, including all counters and `latest`.
        header.version.store(LAYOUT_VERSION.to_le(), Ordering::Relaxed);
        header.width.store(layout.width.to_le(), Ordering::Relaxed);
        header.height.store(layout.height.to_le(), Ordering::Relaxed);
        header.slots.store(SLOTS.to_le(), Ordering::Relaxed);
        header.slot_bytes.store((layout.slot_bytes as u64).to_le(), Ordering::Relaxed);
        header.epoch.store(epoch.to_le(), Ordering::Relaxed);
        header.holding.store(NONE, Ordering::Relaxed);
        header.magic.store(MAGIC.to_le(), Ordering::Release);
        Ok(Self { map, layout, epoch })
    }

    pub fn open(file: &File) -> Result<Self, ChannelError> {
        let map = map_file(file)?;
        let header = control(&map);
        if u64::from_le(header.magic.load(Ordering::Acquire)) != MAGIC
            || u32::from_le(header.version.load(Ordering::Relaxed)) != LAYOUT_VERSION
            || u32::from_le(header.slots.load(Ordering::Relaxed)) != SLOTS
        {
            return Err(ChannelError::BadLayout("bad magic, version or slot count".into()));
        }
        let layout = Layout::new(u32::from_le(header.width.load(Ordering::Relaxed)), u32::from_le(header.height.load(Ordering::Relaxed)))
            .map_err(|_| ChannelError::BadLayout("invalid dimensions".into()))?;
        if layout.len != map.len() || u64::from_le(header.slot_bytes.load(Ordering::Relaxed)) != layout.slot_bytes as u64 {
            return Err(ChannelError::BadLayout("wrong slot or mapping length".into()));
        }
        let epoch = u64::from_le(header.epoch.load(Ordering::Relaxed));
        Ok(Self { map, layout, epoch })
    }

    pub fn control(&self) -> &Control {
        control(&self.map)
    }

    pub fn now(&self) -> u64 {
        unix_micros().saturating_sub(self.epoch)
    }

    fn metadata(&self, slot: u32) -> *mut Metadata {
        assert!(slot < SLOTS);
        self.map.as_mut_ptr().wrapping_add(META + slot as usize * ALIGN).cast()
    }

    fn pixels(&self, slot: u32) -> *mut u8 {
        assert!(slot < SLOTS);
        self.map.as_mut_ptr().wrapping_add(HEADER + slot as usize * self.layout.pitch)
    }

    /// Safety: caller owns a non-latest, unheld slot until publication.
    pub unsafe fn buffer(&mut self, slot: u32, len: usize) -> &mut [u8] {
        assert!(len <= self.layout.slot_bytes);
        // SAFETY: ownership above, checked slot and length, borrow tied to map.
        unsafe { std::slice::from_raw_parts_mut(self.pixels(slot), len) }
    }

    /// Safety: caller still owns the unpublished slot.
    pub unsafe fn write_metadata(&mut self, slot: u32, width: u32, height: u32, seq: u64, now: u64, damage: Damage) {
        let meta = Metadata {
            width: width.to_le(),
            height: height.to_le(),
            stride: (width * 4).to_le(),
            reserved: 0,
            seq: seq.to_le(),
            produced: now.to_le(),
            damage: [damage.x, damage.y, damage.width, damage.height].map(u32::to_le),
        };
        // SAFETY: as above; 64-aligned in the header, disjoint from Control.
        unsafe { self.metadata(slot).write(meta) };
    }

    /// Safety: caller has acquired and pinned this publication until the returned borrow ends.
    pub unsafe fn frame(&self, slot: u32, seq: u64) -> Option<Frame<'_>> {
        // SAFETY: pin covers both the metadata and pixels of the checked slot. One
        // read, so that a writer that ignores the pin cannot change what was judged.
        let meta = unsafe { self.metadata(slot).read_volatile() };
        let width = u32::from_le(meta.width);
        let height = u32::from_le(meta.height);
        let len = self.layout.pixel_len(width, height).ok()?;
        let stride = u32::from_le(meta.stride);
        if stride != width * 4 || u64::from_le(meta.seq) != seq {
            return None;
        }
        let [x, y, w, h] = meta.damage.map(u32::from_le);
        Some(Frame {
            width,
            height,
            stride,
            seq,
            produced_at_micros: u64::from_le(meta.produced),
            damage: Damage { x, y, width: w, height: h },
            // SAFETY: validated dimensions bound len to this pinned slot.
            bgra: unsafe { std::slice::from_raw_parts(self.pixels(slot), len) },
        })
    }

    // Always in bounds, including after the monotonic u32 counters wrap.
    pub fn record(&self, index: u32) -> *mut [u8; RECORD_BYTES] {
        self.map.as_mut_ptr().wrapping_add(self.layout.ring + (index % CAPACITY) as usize * RECORD_BYTES).cast()
    }
}
