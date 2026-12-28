use crate::error::{Error, Result};
use std::{
    cell::UnsafeCell,
    collections::VecDeque,
    ffi::c_void,
    mem::size_of,
    ptr::null_mut,
    sync::atomic::{AtomicBool, Ordering},
};
use windows_sys::Win32::Media::{Audio::*, MM_WIM_DATA, MM_WOM_DONE};

pub(super) const INPUT_RATE: u32 = 16_000;
pub(super) const OUTPUT_RATE: u32 = 24_000;
const INPUT_CHUNK: usize = INPUT_RATE as usize * 2 / 25; // 40 ms of mono PCM16
const INPUT_BUFFERS: usize = 12;
const MAX_PENDING_OUTPUT: usize = OUTPUT_RATE as usize * 2 * 45;
const HEADER_SIZE: u32 = size_of::<WAVEHDR>() as u32;

fn pcm(rate: u32) -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 1,
        nSamplesPerSec: rate,
        nAvgBytesPerSec: rate * 2,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    }
}

// RMS of mono signed PCM16 with fixed gain for quiet speech. No samples
// leave the native audio path.
#[cfg(feature = "desktop")]
pub(super) fn level(bytes: &[u8]) -> f32 {
    let energy: f32 = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            let sample = f32::from(i16::from_le_bytes(*pair)) / 32768.0;
            sample * sample
        })
        .sum();
    ((energy / (bytes.len() / 2).max(1) as f32).sqrt() * 5.0).min(1.0)
}

struct Buffer {
    #[cfg(feature = "desktop")]
    level: f32,
    header: Box<UnsafeCell<WAVEHDR>>,
    bytes: Box<[UnsafeCell<u8>]>,
    complete: Box<AtomicBool>,
}

impl Buffer {
    fn new(data: Vec<u8>) -> Self {
        let mut bytes: Box<[_]> = data.into_iter().map(UnsafeCell::new).collect();
        let complete = Box::new(AtomicBool::new(false));
        let header = WAVEHDR {
            lpData: bytes.as_mut_ptr().cast(),
            dwBufferLength: bytes.len() as u32,
            dwUser: (&raw const *complete) as usize,
            ..WAVEHDR::default()
        };
        Self {
            #[cfg(feature = "desktop")]
            level: 0.0,
            header: Box::new(UnsafeCell::new(header)),
            bytes,
            complete,
        }
    }

    fn ptr(&self) -> *mut WAVEHDR {
        self.header.get()
    }

    fn done(&self) -> bool {
        self.complete.load(Ordering::Acquire)
    }

    fn recorded(&self) -> Vec<u8> {
        // Call only after the completion callback or waveInReset has returned the buffer.
        let length =
            unsafe { (&raw const (*self.ptr()).dwBytesRecorded).read_unaligned() } as usize;
        let length = length.min(self.bytes.len()) & !1;
        self.bytes[..length]
            .iter()
            .map(|b| unsafe { b.get().read() })
            .collect()
    }
}

unsafe extern "system" fn completed(
    _device: *mut c_void,
    message: u32,
    _instance: usize,
    parameter: usize,
    _unused: usize,
) {
    if matches!(message, MM_WIM_DATA | MM_WOM_DONE) {
        // WinMM supplies the submitted header. Its dwUser points to the buffer's
        // atomic flag. Both allocations live until the callback or device close.
        let header = parameter as *const WAVEHDR;
        let flag = unsafe { (&raw const (*header).dwUser).read_unaligned() } as *const AtomicBool;
        unsafe { (*flag).store(true, Ordering::Release) };
    }
}

pub(super) struct Microphone {
    device: HWAVEIN,
    buffers: Vec<Buffer>,
    next: usize,
}

impl Microphone {
    pub(super) fn open() -> Result<Self> {
        let mut device = null_mut();
        // The driver copies the format during open.
        let code = unsafe {
            waveInOpen(
                &mut device,
                WAVE_MAPPER,
                &pcm(INPUT_RATE),
                completed as *const () as usize,
                0,
                CALLBACK_FUNCTION,
            )
        };
        check(code, "open your default microphone at 16 kHz")?;
        Ok(Self {
            device,
            buffers: Vec::new(),
            next: 0,
        })
    }

    pub(super) fn start(&mut self) -> Result<()> {
        for _ in 0..INPUT_BUFFERS {
            let buffer = Buffer::new(vec![0u8; INPUT_CHUNK]);
            let code = unsafe { waveInPrepareHeader(self.device, buffer.ptr(), HEADER_SIZE) };
            check(code, "prepare microphone capture")?;
            let header = buffer.ptr();
            self.buffers.push(buffer);
            check(
                unsafe { waveInAddBuffer(self.device, header, HEADER_SIZE) },
                "queue microphone capture",
            )?;
        }
        check(
            unsafe { waveInStart(self.device) },
            "start microphone capture",
        )
    }

    pub(super) fn next_chunk(&mut self) -> Result<Option<Vec<u8>>> {
        let buffer = &self.buffers[self.next];
        if !buffer.done() {
            return Ok(None);
        }
        let data = buffer.recorded();
        buffer.complete.store(false, Ordering::Relaxed);
        // Requeued headers which receive no new data must not replay their old bytes.
        unsafe { (&raw mut (*buffer.ptr()).dwBytesRecorded).write_unaligned(0) };
        check(
            unsafe { waveInAddBuffer(self.device, buffer.ptr(), HEADER_SIZE) },
            "queue microphone capture",
        )?;
        self.next = (self.next + 1) % self.buffers.len();
        Ok(Some(data))
    }

    pub(super) fn finish(&mut self) -> Result<Vec<Vec<u8>>> {
        self.reset()?;
        let chunks = (0..self.buffers.len())
            .map(|i| &self.buffers[(self.next + i) % self.buffers.len()])
            .map(Buffer::recorded)
            .filter(|data| !data.is_empty())
            .collect();
        self.release()?;
        Ok(chunks)
    }

    pub(super) fn discard(&mut self) -> Result<()> {
        if self.buffers.is_empty() {
            return Ok(());
        }
        self.reset()?;
        self.release()
    }

    fn reset(&self) -> Result<()> {
        check(
            unsafe { waveInReset(self.device) },
            "stop microphone capture",
        )
    }

    fn release(&mut self) -> Result<()> {
        while let Some(buffer) = self.buffers.last() {
            check(
                unsafe { waveInUnprepareHeader(self.device, buffer.ptr(), HEADER_SIZE) },
                "release microphone capture",
            )?;
            self.buffers.pop();
        }
        self.next = 0;
        Ok(())
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        // Reset returns queued buffers before attempting to release the native headers.
        unsafe { waveInReset(self.device) };
        for buffer in &self.buffers {
            unsafe { waveInUnprepareHeader(self.device, buffer.ptr(), HEADER_SIZE) };
        }
        if unsafe { waveInClose(self.device) } != 0 {
            // A driver which refuses to close may still own native pointers.
            std::mem::forget(std::mem::take(&mut self.buffers));
        }
    }
}

pub(super) struct Speakers {
    device: HWAVEOUT,
    buffers: VecDeque<Buffer>,
    queued_bytes: usize,
}

impl Speakers {
    pub(super) fn open() -> Result<Self> {
        let mut device = null_mut();
        let code = unsafe {
            waveOutOpen(
                &mut device,
                WAVE_MAPPER,
                &pcm(OUTPUT_RATE),
                completed as *const () as usize,
                0,
                CALLBACK_FUNCTION,
            )
        };
        check(code, "open your default speakers at 24 kHz")?;
        Ok(Self {
            device,
            buffers: VecDeque::new(),
            queued_bytes: 0,
        })
    }

    pub(super) fn can_queue(&self, bytes: usize) -> bool {
        self.queued_bytes.saturating_add(bytes) <= MAX_PENDING_OUTPUT
    }

    pub(super) fn queue(&mut self, bytes: Vec<u8>) -> Result<()> {
        if !self.can_queue(bytes.len()) {
            return Err(Error::Turn(
                "Gemini sent more audio than the playback queue can hold.",
            ));
        }
        #[cfg(feature = "desktop")]
        let amplitude = level(&bytes);
        let buffer = Buffer::new(bytes);
        #[cfg(feature = "desktop")]
        let buffer = Buffer {
            level: amplitude,
            ..buffer
        };
        let code = unsafe { waveOutPrepareHeader(self.device, buffer.ptr(), HEADER_SIZE) };
        check(code, "prepare speaker playback")?;
        let header = buffer.ptr();
        self.queued_bytes += buffer.bytes.len();
        self.buffers.push_back(buffer);
        check(
            unsafe { waveOutWrite(self.device, header, HEADER_SIZE) },
            "play Gemini audio",
        )
    }

    #[cfg(feature = "desktop")]
    pub(super) fn playing_level(&self) -> f32 {
        // Meter the first buffer still being played by WinMM, not the latest
        // network packet, which could be queued seconds into the future.
        self.buffers
            .iter()
            .find(|b| !b.done())
            .map_or(0.0, |b| b.level)
    }

    pub(super) fn drained(&mut self) -> Result<bool> {
        while let Some(buffer) = self.buffers.front() {
            if !buffer.done() {
                break;
            }
            check(
                unsafe { waveOutUnprepareHeader(self.device, buffer.ptr(), HEADER_SIZE) },
                "release played audio",
            )?;
            self.queued_bytes -= buffer.bytes.len();
            self.buffers.pop_front();
        }
        Ok(self.buffers.is_empty())
    }

    pub(super) fn discard(&mut self) -> Result<()> {
        if self.buffers.is_empty() {
            return Ok(());
        }
        check(
            unsafe { waveOutReset(self.device) },
            "stop speaker playback",
        )?;
        while let Some(buffer) = self.buffers.front() {
            check(
                unsafe { waveOutUnprepareHeader(self.device, buffer.ptr(), HEADER_SIZE) },
                "release stopped audio",
            )?;
            self.queued_bytes -= buffer.bytes.len();
            self.buffers.pop_front();
        }
        Ok(())
    }
}

impl Drop for Speakers {
    fn drop(&mut self) {
        // Reset immediately silences the device and returns the queued buffers.
        unsafe { waveOutReset(self.device) };
        for buffer in &self.buffers {
            unsafe { waveOutUnprepareHeader(self.device, buffer.ptr(), HEADER_SIZE) };
        }
        if unsafe { waveOutClose(self.device) } != 0 {
            std::mem::forget(std::mem::take(&mut self.buffers));
        }
    }
}

fn check(code: u32, operation: &'static str) -> Result<()> {
    if code == 0 {
        return Ok(());
    }
    Err(Error::Setup(format!(
        "Could not {operation} (Windows audio error {code}). Check the default Windows audio devices and microphone access."
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "desktop")]
    #[test]
    fn orb_meter_uses_bounded_pcm16_levels() {
        assert_eq!(level(&[]), 0.0);
        assert_eq!(level(&[0, 0, 0, 0]), 0.0);
        assert_eq!(level(&i16::MIN.to_le_bytes()), 1.0);
        let quiet = level(&1024_i16.to_le_bytes());
        assert!(quiet > 0.0 && quiet < level(&2048_i16.to_le_bytes()));
        assert_eq!(quiet, level(&(-1024_i16).to_le_bytes()));
    }

    #[test]
    fn winmm_completion_exposes_only_the_recorded_pcm_bytes() {
        let buffer = Buffer::new(vec![1, 2, 3, 4, 5, 6]);
        assert!(!buffer.done());
        unsafe {
            (&raw mut (*buffer.ptr()).dwBytesRecorded).write_unaligned(3);
            completed(null_mut(), MM_WIM_DATA, 0, buffer.ptr() as usize, 0);
        }
        assert!(buffer.done());
        assert_eq!(buffer.recorded(), [1, 2]);
        buffer.complete.store(false, Ordering::Relaxed);
        unsafe { (&raw mut (*buffer.ptr()).dwBytesRecorded).write_unaligned(0) };
        assert!(!buffer.done());
        assert!(buffer.recorded().is_empty());
    }

    #[test]
    #[ignore = "requires permission to capture the default Windows microphone"]
    fn hardware_reuses_devices_after_discarding_native_buffers() {
        let mut input = Microphone::open().unwrap();
        let mut output = Speakers::open().unwrap();
        input.start().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
        input.discard().unwrap();
        assert!(input.buffers.is_empty());
        assert_eq!(input.next, 0);
        input.start().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(180));
        assert!(!input.finish().unwrap().is_empty());
        assert!(input.buffers.is_empty());
        output.queue(vec![0; OUTPUT_RATE as usize * 2]).unwrap();
        output.discard().unwrap();
        assert!(output.drained().unwrap());
        assert_eq!(output.queued_bytes, 0);
        output.queue(vec![0; OUTPUT_RATE as usize / 5]).unwrap();
        for _ in 0..60 {
            if output.drained().unwrap() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        panic!("speaker did not drain after restarting playback");
    }
}
