use crate::model::text;
use std::{
    mem::{size_of, zeroed},
    ptr::{addr_of, null_mut, read_unaligned, read_volatile},
};
use windows_sys::Win32::Media::Audio::*;

const BYTES: u32 = size_of::<WAVEHDR>() as u32;
pub fn devices() -> Vec<(u32, String)> {
    let mut list = vec![(u32::MAX, "По умолчанию".into())];
    unsafe {
        for id in 0..waveInGetNumDevs() {
            let mut caps: WAVEINCAPSW = zeroed();
            if waveInGetDevCapsW(id as usize, &mut caps, size_of::<WAVEINCAPSW>() as u32) == 0 {
                let name = caps.szPname;
                list.push((id, text(&name)))
            }
        }
    }
    list
}
fn check(code: u32) -> Result<(), String> {
    if code == 0 {
        return Ok(());
    }
    let mut msg = [0u16; 256];
    unsafe {
        waveInGetErrorTextW(code, msg.as_mut_ptr(), 256);
    }
    Err(format!("Микрофон: {}", text(&msg)))
}
struct Buffer {
    header: Box<WAVEHDR>,
    pcm: Box<[i16; 960]>,
}
pub struct Mic {
    handle: HWAVEIN,
    buffers: Vec<Buffer>,
    next: usize,
}
impl Mic {
    pub fn open(name: &str) -> Result<Self, String> {
        let id = if name.is_empty() {
            u32::MAX
        } else {
            devices()
                .into_iter()
                .find(|(_, s)| s == name)
                .ok_or("Микрофон отключён")?
                .0
        };
        unsafe {
            let format = WAVEFORMATEX {
                wFormatTag: 1,
                nChannels: 1,
                nSamplesPerSec: 48000,
                nAvgBytesPerSec: 96000,
                nBlockAlign: 2,
                wBitsPerSample: 16,
                cbSize: 0,
            };
            let mut handle = null_mut();
            check(waveInOpen(&mut handle, id, &format, 0, 0, 0))?;
            let mut mic = Self {
                handle,
                buffers: Vec::with_capacity(6),
                next: 0,
            };
            for _ in 0..6 {
                let mut pcm = Box::new([0i16; 960]);
                let mut header = Box::new(WAVEHDR {
                    lpData: pcm.as_mut_ptr().cast(),
                    dwBufferLength: 1920,
                    ..zeroed()
                });
                check(waveInPrepareHeader(handle, &mut *header, BYTES))?;
                mic.buffers.push(Buffer { header, pcm });
            }
            for b in &mut mic.buffers {
                check(waveInAddBuffer(handle, &mut *b.header, BYTES))?;
            }
            check(waveInStart(handle))?;
            Ok(mic)
        }
    }
    pub fn read(&mut self, mut observe: impl FnMut(&[i16], f32)) -> Result<Option<f32>, String> {
        let mut result = None;
        // Consume queued buffers in capture order, including across wraparound.
        for _ in 0..self.buffers.len() {
            let b = &mut self.buffers[self.next];
            // WinMM owns both allocations until WHDR_DONE. Read packed fields without references.
            unsafe {
                let h = std::ptr::addr_of_mut!(*b.header);
                if read_volatile(addr_of!((*h).dwFlags)) & WHDR_DONE == 0 {
                    break;
                }
                let count = (read_unaligned(addr_of!((*h).dwBytesRecorded)) as usize / 2).min(960);
                let sum: f32 = b.pcm[..count].iter().map(|&x| (x as f32).powi(2)).sum();
                let rms = (sum / count.max(1) as f32).sqrt() / 32768.;
                if count == 960 {
                    observe(&b.pcm[..count], rms);
                }
                result = Some(rms.max(result.unwrap_or(0.)));
                check(waveInAddBuffer(self.handle, h, BYTES))?;
                self.next = (self.next + 1) % self.buffers.len();
            }
        }
        Ok(result)
    }
}
impl Drop for Mic {
    fn drop(&mut self) {
        unsafe {
            waveInReset(self.handle);
            for mut b in self.buffers.drain(..) {
                if waveInUnprepareHeader(self.handle, &mut *b.header, BYTES) != 0 {
                    std::mem::forget(b)
                }
            }
            waveInClose(self.handle);
        }
    }
}
