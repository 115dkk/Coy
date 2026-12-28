//! Wire format: byte 0 = tag (1..12 in enum order). Byte 1 = modifiers,
//! button, or selection-present; byte 2 = clicks or first string length;
//! byte 3 = optional KeyDown text length (255 = None). Starting at 4: LE
//! f32 coordinates/deltas, u32 dimensions/scale or selection endpoints, or
//! u64 ping time, in declaration order. UTF-8 strings are concatenated at 20.
//! Pointer and scroll coordinates are logical pixels from the view's top-left
//! corner, whatever the frame's scale: the engine multiplies them by the scale
//! `Resize` gave it (ADR 0009).
//! Only KeyDown can exceed 256 bytes: the excess starts at byte 0 of the next
//! record. Both records are committed or dropped together, even across wrap.
use crate::ChannelError;
use crate::region::{CAPACITY, RECORD_BYTES, Region};
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};

/// Text fields are truncated independently at a UTF-8 boundary to 200 bytes.
#[derive(Clone, Debug, PartialEq)]
pub enum InputEvent {
    PointerMove {
        x: f32,
        y: f32,
    },
    PointerDown {
        x: f32,
        y: f32,
        button: u8,
        clicks: u8,
    },
    PointerUp {
        x: f32,
        y: f32,
        button: u8,
    },
    Scroll {
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
    },
    KeyDown {
        key: String,
        text: Option<String>,
        modifiers: u8,
    },
    KeyUp {
        key: String,
        modifiers: u8,
    },
    /// Marked text with optional selection (UTF-8 byte offsets).
    ImeUpdate {
        text: String,
        selection: Option<(u32, u32)>,
    },
    ImeCommit {
        text: String,
    },
    ImeDismissed,
    Resize {
        width: u32,
        height: u32,
        scale_milli: u32,
    },
    Ping {
        sent_at_micros: u64,
    },
    /// The person has begun answering this prompt. The text stays on the desktop.
    DialogEdit {
        id: u64,
    },
}

impl InputEvent {
    pub fn dialog_edit(id: u64) -> Self {
        Self::DialogEdit { id }
    }
}

const TEXT: usize = 20;
const LIMIT: usize = 200;
const ABSENT: u8 = 255;

type Record = [u8; RECORD_BYTES];
struct Packet([Record; 2]);

impl Packet {
    fn encode(event: &InputEvent) -> Self {
        use InputEvent::*;
        let mut packet = Self([[0; RECORD_BYTES]; 2]);
        let bytes = packet.0.as_flattened_mut();
        let mut put = |offset: usize, value: u32| bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        let mut strings = None;
        let (tag, flags) = match event {
            PointerMove { x, y } | PointerDown { x, y, .. } | PointerUp { x, y, .. } | Scroll { x, y, .. } => {
                put(4, x.to_bits());
                put(8, y.to_bits());
                match event {
                    PointerDown { button, clicks, .. } => {
                        bytes[2] = *clicks;
                        (2, *button)
                    }
                    PointerUp { button, .. } => (3, *button),
                    Scroll { dx, dy, .. } => {
                        put(12, dx.to_bits());
                        put(16, dy.to_bits());
                        (4, 0)
                    }
                    _ => (1, 0),
                }
            }
            KeyDown { key, text, modifiers } => {
                strings = Some((key, text.as_ref()));
                (5, *modifiers)
            }
            KeyUp { key, modifiers } => {
                strings = Some((key, None));
                (6, *modifiers)
            }
            ImeUpdate { text, selection } => {
                strings = Some((text, None));
                if let Some((start, end)) = selection {
                    // Keep valid byte offsets inside the transmitted prefix.
                    let end_of_text = text.floor_char_boundary(LIMIT) as u32;
                    put(4, (*start).min(end_of_text));
                    put(8, (*end).min(end_of_text));
                }
                (7, u8::from(selection.is_some()))
            }
            ImeCommit { text } => {
                strings = Some((text, None));
                (8, 0)
            }
            ImeDismissed => (9, 0),
            Resize { width, height, scale_milli } => {
                put(4, *width);
                put(8, *height);
                put(12, *scale_milli);
                (10, 0)
            }
            DialogEdit { id } => {
                bytes[4..12].copy_from_slice(&id.to_le_bytes());
                (12, 0)
            }
            Ping { sent_at_micros } => {
                bytes[4..12].copy_from_slice(&sent_at_micros.to_le_bytes());
                (11, 0)
            }
        };
        bytes[0] = tag;
        bytes[1] = flags;
        if let Some((first, second)) = strings {
            let mut pos = TEXT;
            for (index, field) in [(2, Some(first)), (3, second)] {
                if let Some(s) = field {
                    let len = s.floor_char_boundary(LIMIT);
                    bytes[index] = len as u8;
                    bytes[pos..pos + len].copy_from_slice(&s.as_bytes()[..len]);
                    pos += len;
                } else {
                    bytes[index] = ABSENT;
                }
            }
        }
        packet
    }

    fn records(&self) -> u32 {
        let [tag, _, key, text, ..] = self.0[0];
        if tag == 5 && text != ABSENT && TEXT + key as usize + text as usize > RECORD_BYTES { 2 } else { 1 }
    }

    fn decode(&self) -> Option<InputEvent> {
        use InputEvent::*;
        let b = self.0.as_flattened();
        let word = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        let float = |i| f32::from_bits(word(i));
        let string = |pos: usize, len: u8| {
            let len = len as usize;
            if len > LIMIT {
                return None;
            }
            String::from_utf8(b.get(pos..pos + len)?.to_vec()).ok()
        };
        let first = || string(TEXT, b[2]);
        Some(match b[0] {
            1 => PointerMove { x: float(4), y: float(8) },
            2 => PointerDown { x: float(4), y: float(8), button: b[1], clicks: b[2] },
            3 => PointerUp { x: float(4), y: float(8), button: b[1] },
            4 => Scroll { x: float(4), y: float(8), dx: float(12), dy: float(16) },
            5 => KeyDown { key: first()?, text: if b[3] == ABSENT { None } else { Some(string(TEXT + b[2] as usize, b[3])?) }, modifiers: b[1] },
            6 => KeyUp { key: first()?, modifiers: b[1] },
            7 => ImeUpdate { text: first()?, selection: (b[1] != 0).then(|| (word(4), word(8))) },
            8 => ImeCommit { text: first()? },
            9 => ImeDismissed,
            10 => Resize { width: word(4), height: word(8), scale_milli: word(12) },
            12 => DialogEdit { id: u64::from(word(4)) | u64::from(word(8)) << 32 },
            11 => Ping { sent_at_micros: u64::from(word(4)) | u64::from(word(8)) << 32 },
            _ => return None,
        })
    }
}

impl Region {
    pub fn send(&mut self, event: &InputEvent) -> Result<(), ChannelError> {
        let h = self.control();
        let head = u32::from_le(h.head.load(Relaxed));
        let used = head.wrapping_sub(u32::from_le(h.tail.load(Acquire)));
        if used > CAPACITY {
            return Err(ChannelError::BadLayout("invalid input counters".into()));
        }
        let packet = Packet::encode(event);
        let count = packet.records();
        if CAPACITY - used < count {
            // Sole input producer, including for this counter.
            let drops = u64::from_le(h.dropped.load(Relaxed));
            h.dropped.store(drops.saturating_add(1).to_le(), Release);
            return Ok(());
        }
        for i in 0..count {
            // SAFETY: acquired tail frees this space. Sole producer; the
            // consumer cannot reach these records until the head release.
            unsafe { self.record(head.wrapping_add(i)).write(packet.0[i as usize]) };
        }
        h.head.store(head.wrapping_add(count).to_le(), Release);
        Ok(())
    }

    pub fn drain(&mut self) -> Vec<InputEvent> {
        let h = self.control();
        let mut tail = u32::from_le(h.tail.load(Relaxed));
        let head = u32::from_le(h.head.load(Acquire));
        let mut events = Vec::new();
        while (1..=CAPACITY).contains(&head.wrapping_sub(tail)) {
            // SAFETY: acquired head exposes all completed records. No record
            // can be reused before this sole consumer releases the new tail.
            let mut packet = Packet([unsafe { self.record(tail).read() }, [0; RECORD_BYTES]]);
            tail = tail.wrapping_add(1);
            if packet.records() == 2 {
                if tail == head {
                    break;
                }
                // SAFETY: the second record is within the same acquired range.
                packet.0[1] = unsafe { self.record(tail).read() };
                tail = tail.wrapping_add(1);
            }
            if let Some(event) = packet.decode() {
                events.push(event);
            }
        }
        h.tail.store(tail.to_le(), Release);
        events
    }
}
