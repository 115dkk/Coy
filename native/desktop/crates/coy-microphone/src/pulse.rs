// SPDX-License-Identifier: Apache-2.0

//! The ABI in pulse/{simple,sample,def}.h. Neither PulseAudio nor PipeWire is required to start Coy.

use std::ffi::{c_char, c_int, c_void};
use std::ptr::{NonNull, null};

use libloading::Library;

use super::{RATE, Source, Trouble};

const PA_STREAM_RECORD: c_int = 2;
const PA_SAMPLE_S16LE: c_int = 3;
const FRAMES: usize = (RATE / 50) as usize; // 20 ms

#[repr(C)]
struct SampleSpec {
    format: c_int,
    rate: u32,
    channels: u8,
}

#[repr(C)]
struct BufferAttr {
    maxlength: u32,
    tlength: u32,
    prebuf: u32,
    minreq: u32,
    fragsize: u32,
}

type New = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    c_int,
    *const c_char,
    *const c_char,
    *const SampleSpec,
    *const c_void,
    *const BufferAttr,
    *mut c_int,
) -> *mut c_void;
type Read = unsafe extern "C" fn(*mut c_void, *mut c_void, usize, *mut c_int) -> c_int;
type Free = unsafe extern "C" fn(*mut c_void);

struct Pulse {
    stream: NonNull<c_void>,
    read: Read,
    free: Free,
    _library: Library,
}

pub(super) fn open() -> Result<impl Source, Trouble> {
    // SAFETY: Load the system library by its ABI version, using the signatures from simple.h. Pulse holds the library until after free.
    let (library, new, read, free) = unsafe {
        let library = Library::new("libpulse-simple.so.0").map_err(|_| Trouble::NoSoundSystem)?;
        let new = *library.get::<New>(b"pa_simple_new").map_err(|_| Trouble::NoSoundSystem)?;
        let read = *library.get::<Read>(b"pa_simple_read").map_err(|_| Trouble::NoSoundSystem)?;
        let free = *library.get::<Free>(b"pa_simple_free").map_err(|_| Trouble::NoSoundSystem)?;
        (library, new, read, free)
    };
    let spec = SampleSpec { format: PA_SAMPLE_S16LE, rate: RATE, channels: 1 };
    let attr = BufferAttr { maxlength: u32::MAX, tlength: u32::MAX, prebuf: u32::MAX, minreq: u32::MAX, fragsize: 2 * FRAMES as u32 };
    let mut error = 0;
    // SAFETY: Null selects the default server, source and channel map. Strings are terminated and the other arguments live through the call.
    let stream = unsafe { new(null(), c"Coy".as_ptr(), PA_STREAM_RECORD, null(), c"Dictation".as_ptr(), &spec, null(), &attr, &mut error) };
    let stream = NonNull::new(stream).ok_or_else(|| trouble(error))?;
    Ok(Pulse { stream, read, free, _library: library })
}

impl Source for Pulse {
    fn read(&mut self, packet: &mut Vec<i16>) -> Result<(), Trouble> {
        let mut error = 0;
        packet.resize(FRAMES, 0);
        // SAFETY: We own the open stream exclusively. The packet has space for exactly this many bytes and every bit pattern is an i16.
        if unsafe { (self.read)(self.stream.as_ptr(), packet.as_mut_ptr().cast(), FRAMES * 2, &mut error) } < 0 {
            return Err(trouble(error));
        }
        #[cfg(target_endian = "big")]
        for sample in packet {
            *sample = i16::from_le(*sample);
        }
        Ok(())
    }
}

impl Drop for Pulse {
    fn drop(&mut self) {
        // SAFETY: The stream came from pa_simple_new, has no read in flight and is freed exactly once, before unloading its library.
        unsafe { (self.free)(self.stream.as_ptr()) };
    }
}

fn trouble(code: c_int) -> Trouble {
    match code {
        1 => Trouble::NotAllowed,    // PA_ERR_ACCESS
        5 => Trouble::NoMicrophone,  // PA_ERR_NOENTITY
        6 => Trouble::NoSoundSystem, // PA_ERR_CONNECTIONREFUSED
        26 => Trouble::Busy,         // PA_ERR_BUSY
        _ => Trouble::Other(format!("PulseAudio error {code}")),
    }
}
