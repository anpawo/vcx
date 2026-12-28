//! Plays 24 kHz mono 16-bit sound while it is still arriving, on the Mac's current output (AudioToolbox's AudioQueue).

use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

pub const FULL_VOLUME: f32 = 1.0;
const RATE: f64 = 24_000.0;
const SAMPLE_BYTES: usize = 2;
/// Sound held before the first note, so a late piece does not cut the voice.
const LEAD_BYTES: usize = 24_000 * SAMPLE_BYTES * 4 / 10;
/// A buffer is given back once read, a little before it is heard.
const TAIL: Duration = Duration::from_millis(250);
const POLL: Duration = Duration::from_millis(50);
const LINEAR_PCM: u32 = u32::from_be_bytes(*b"lpcm");
const SIGNED_PACKED: u32 = 4 | 8;
const VOLUME: u32 = 1;

#[repr(C)]
struct Format {
    rate: f64,
    id: u32,
    flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels: u32,
    bits: u32,
    reserved: u32,
}

#[repr(C)]
struct Buffer {
    capacity: u32,
    data: *mut c_void,
    size: u32,
}

type Queue = *mut c_void;
type Read = unsafe extern "C" fn(user: *mut c_void, queue: Queue, buffer: *mut Buffer);

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioQueueNewOutput(format: *const Format, read: Read, user: *mut c_void, run_loop: *mut c_void, mode: *mut c_void, flags: u32, queue: *mut Queue) -> i32;
    fn AudioQueueAllocateBuffer(queue: Queue, size: u32, buffer: *mut *mut Buffer) -> i32;
    fn AudioQueueFreeBuffer(queue: Queue, buffer: *mut Buffer) -> i32;
    fn AudioQueueEnqueueBuffer(queue: Queue, buffer: *mut Buffer, packets: u32, descriptions: *const c_void) -> i32;
    fn AudioQueueSetParameter(queue: Queue, parameter: u32, value: f32) -> i32;
    fn AudioQueueStart(queue: Queue, at: *const c_void) -> i32;
    fn AudioQueueDispose(queue: Queue, at_once: u8) -> i32;
}

/// SAFETY: AudioToolbox calls it with the queue's own buffer and the `left` that `Player` keeps alive until it is disposed.
unsafe extern "C" fn read(user: *mut c_void, queue: Queue, buffer: *mut Buffer) {
    unsafe {
        AudioQueueFreeBuffer(queue, buffer);
        (*user.cast::<AtomicUsize>()).fetch_sub(1, Ordering::Release);
    }
}

pub struct Player {
    queue: Queue,
    /// Buffers not read yet.
    left: Arc<AtomicUsize>,
    /// Half a sample, when a piece ends inside one.
    half: Option<u8>,
    held: usize,
    started: bool,
}

impl Player {
    pub fn open(volume: f32) -> Result<Self, String> {
        let bytes = SAMPLE_BYTES as u32;
        let format = Format { rate: RATE, id: LINEAR_PCM, flags: SIGNED_PACKED, bytes_per_packet: bytes, frames_per_packet: 1, bytes_per_frame: bytes, channels: 1, bits: 8 * bytes, reserved: 0 };
        let left = Arc::new(AtomicUsize::new(0));
        let mut queue = null_mut();
        // SAFETY: `format` outlives the call, and `left` outlives the queue: `drop` disposes the queue first.
        said(unsafe { AudioQueueNewOutput(&raw const format, read, Arc::as_ptr(&left).cast_mut().cast(), null_mut(), null_mut(), 0, &raw mut queue) })?;
        let player = Self { queue, left, half: None, held: 0, started: false };
        // SAFETY: the queue was just made.
        said(unsafe { AudioQueueSetParameter(player.queue, VOLUME, volume) })?;
        Ok(player)
    }

    pub fn play(&mut self, sound: &[u8]) -> Result<(), String> {
        let mut samples: Vec<u8> = self.half.take().into_iter().chain(sound.iter().copied()).collect();
        if samples.len() % SAMPLE_BYTES != 0 {
            self.half = samples.pop();
        }
        if samples.is_empty() {
            return Ok(());
        }
        let size = u32::try_from(samples.len()).map_err(|_| "Too much sound at once.")?;
        let mut buffer = null_mut();
        // SAFETY: the buffer is allocated for `size` bytes, filled with as many, then handed to its queue, whose callback frees it.
        unsafe {
            said(AudioQueueAllocateBuffer(self.queue, size, &raw mut buffer))?;
            std::ptr::copy_nonoverlapping(samples.as_ptr(), (*buffer).data.cast(), samples.len());
            (*buffer).size = size;
            self.left.fetch_add(1, Ordering::Acquire);
            said(AudioQueueEnqueueBuffer(self.queue, buffer, 0, std::ptr::null()))?;
        }
        self.held += samples.len();
        if self.held >= LEAD_BYTES { self.begin() } else { Ok(()) }
    }

    fn begin(&mut self) -> Result<(), String> {
        if self.started {
            return Ok(());
        }
        self.started = true;
        // SAFETY: the queue lives as long as `self`.
        said(unsafe { AudioQueueStart(self.queue, std::ptr::null()) })
    }

    /// Lets what is left be heard, for as long as it is `wanted`.
    pub fn finish(mut self, wanted: impl Fn() -> bool) {
        if self.begin().is_err() {
            return;
        }
        while self.left.load(Ordering::Acquire) > 0 {
            if !wanted() {
                return;
            }
            thread::sleep(POLL);
        }
        thread::sleep(TAIL);
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // SAFETY: disposed once, at once: no callback runs after it, so `left` may go.
        unsafe { AudioQueueDispose(self.queue, 1) };
    }
}

fn said(status: i32) -> Result<(), String> {
    if status == 0 { Ok(()) } else { Err(format!("the Mac's sound output refused ({status}).")) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    #[ignore = "opens the Mac's sound output, at volume 0"]
    fn plays_a_second_of_sound_in_a_second_and_stops_at_once_when_told() {
        let second = vec![0u8; 48_000];
        let played = |wanted: bool| {
            let mut player = Player::open(0.0).unwrap();
            for piece in second.chunks(4_801) {
                player.play(piece).unwrap();
            }
            let start = Instant::now();
            player.finish(|| wanted);
            start.elapsed()
        };

        let (whole, cut) = (played(true), played(false));

        assert!((0.9..1.8).contains(&whole.as_secs_f64()), "{whole:?}");
        assert!(cut < Duration::from_millis(300), "{cut:?}");
    }
}
