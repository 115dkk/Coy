// SPDX-License-Identifier: Apache-2.0

use windows::Win32::Foundation::{E_ACCESSDENIED, ERROR_NOT_FOUND, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_DEVICE_IN_USE, AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_E_SERVICE_NOT_RUNNING, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioCaptureClient, IAudioClient,
    IMMDeviceEnumerator, MMDeviceEnumerator, WAVE_FORMAT_PCM, WAVEFORMATEX, eCapture, eConsole,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::{Error, Owned};

use super::{RATE, Source, Trouble};

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: Created only after a successful CoInitializeEx and dropped on the same thread, after releasing all COM references.
        unsafe { CoUninitialize() };
    }
}

struct Wasapi {
    // Drop in this order: release the service before its client, and keep the event and apartment alive through both.
    capture: IAudioCaptureClient,
    client: IAudioClient,
    event: Owned<HANDLE>,
    _apartment: Apartment,
}

pub(super) fn open() -> Result<impl Source, Trouble> {
    // SAFETY: This is a dedicated new thread. The reserved argument is null. Apartment balances success, including S_FALSE.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let apartment = Apartment;
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 1,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * 2,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY | AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
    // SAFETY: We own the new, unnamed, auto-reset event. COM is initialized here; all interfaces stay on this thread. The PCM format is
    // complete without extension bytes and lives through Initialize. The event remains live until after the client is released.
    unsafe {
        let event = Owned::new(CreateEventW(None, false, false, None)?);
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let endpoint = devices.GetDefaultAudioEndpoint(eCapture, eConsole)?;
        let client: IAudioClient = endpoint.Activate(CLSCTX_ALL, None)?;
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 0, 0, &format, None)?;
        client.SetEventHandle(*event)?;
        let capture = client.GetService()?;
        client.Start()?;
        Ok(Wasapi { capture, client, event, _apartment: apartment })
    }
}

impl Source for Wasapi {
    fn read(&mut self, packet: &mut Vec<i16>) -> Result<(), Trouble> {
        // SAFETY: Both handles belong to this live stream on the capture thread. Check for more queued packets before waiting. A bounded
        // wait lets us notice device invalidation (on the next GetNextPacketSize) or a stop even if the event is never signalled again.
        unsafe {
            if self.capture.GetNextPacketSize()? == 0 {
                match WaitForSingleObject(*self.event, 100) {
                    WAIT_TIMEOUT => return Ok(()),
                    WAIT_OBJECT_0 => (),
                    _ => return Err(Error::from_thread().into()),
                }
            }
        }
        let mut data = std::ptr::null_mut();
        let mut frames = 0;
        let mut flags = 0;
        // SAFETY: Valid out pointers; a nonempty, non-silent packet contains two bytes per frame in the negotiated format. Copy before
        // releasing the buffer on this thread. AUDCLNT_S_BUFFER_EMPTY produces no packet, so neither dereference nor release in that case.
        unsafe {
            self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
            if frames != 0 {
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                    packet.resize(frames as usize, 0);
                } else {
                    let bytes = std::slice::from_raw_parts(data, frames as usize * 2);
                    packet.extend(bytes.as_chunks::<2>().0.iter().copied().map(i16::from_le_bytes));
                }
                self.capture.ReleaseBuffer(frames)?;
            }
        }
        Ok(())
    }
}

impl Drop for Wasapi {
    fn drop(&mut self) {
        // SAFETY: We successfully started this client and still own it on its COM thread. A disconnected device may already be stopped.
        let _ = unsafe { self.client.Stop() };
    }
}

impl From<Error> for Trouble {
    fn from(error: Error) -> Self {
        match error.code() {
            E_ACCESSDENIED => Self::NotAllowed,
            AUDCLNT_E_DEVICE_IN_USE => Self::Busy,
            AUDCLNT_E_SERVICE_NOT_RUNNING => Self::NoSoundSystem,
            AUDCLNT_E_DEVICE_INVALIDATED => Self::NoMicrophone,
            code if code == ERROR_NOT_FOUND.to_hresult() => Self::NoMicrophone,
            _ => Self::Other(error.to_string()),
        }
    }
}
