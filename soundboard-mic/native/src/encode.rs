//! Mixes the playing sound into the voice just before Discord Opus-encodes it.
//!
//! `opus_encode_float(encoder, pcm, frames, out, max)` takes one 20 ms block of
//! the microphone after noise suppression, echo cancellation and gain control,
//! so the sound is neither filtered nor cancelled as an echo of itself.

use std::{
   ffi::c_void,
   mem,
   sync::{
      Mutex,
      PoisonError,
      atomic::{
         AtomicPtr,
         AtomicU32,
         AtomicUsize,
         Ordering,
      },
   },
};

use crate::{
   gate,
   locate::Encoder,
   player::{
      self,
      Mixed,
   },
};

type Encode = unsafe extern "C" fn(*mut c_void, *const f32, i32, *mut u8, i32) -> i32;

/// The original function, which Sunbird stores before it writes the jump.
pub static ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

/// Where `OpusEncoder` keeps its channel count and sample rate.
static CHANNELS_AT: AtomicUsize = AtomicUsize::new(0);
static RATE_AT: AtomicUsize = AtomicUsize::new(0);

/// The block with the sound mixed in. Allocated up front so the audio thread
/// never allocates.
static SCRATCH: Mutex<Vec<f32>> = Mutex::new(Vec::new());

/// How many more blocks Discord keeps sending after a sound ends. A speaker's
/// last frames are followed by a few more, and a listener that gets none cuts
/// the tail of a sound short.
static HANG: AtomicU32 = AtomicU32::new(0);

/// 20 ms blocks sent after a sound.
const HANGOVER: u32 = 10;

/// Ends a pending hangover, for a sound that starts during it.
pub fn cancel_hangover() {
   HANG.store(0, Ordering::Relaxed);
}

/// Counts one block of the hangover, and lets Discord stop sending after the
/// last.
fn tick_hangover() {
   if HANG.load(Ordering::Relaxed) > 0 && HANG.fetch_sub(1, Ordering::Relaxed) == 1 {
      gate::set(false);
   }
}

/// The longest block Opus takes, 120 ms at 48 kHz, for up to two channels.
const MOST_SAMPLES: usize = 5760 * 2;

pub fn prepare(encoder: &Encoder) {
   CHANNELS_AT.store(encoder.channels, Ordering::Relaxed);
   RATE_AT.store(encoder.rate, Ordering::Relaxed);
   SCRATCH
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .reserve(MOST_SAMPLES);
}

/// # Safety
///
/// Called by Discord as `opus_encode_float`: `encoder` is its encoder, `pcm`
/// holds `frames` frames of its channels, and `out` has room for `max` bytes.
pub unsafe extern "C" fn detour(
   encoder: *mut c_void,
   pcm: *const f32,
   frames: i32,
   out: *mut u8,
   max: i32,
) -> i32 {
   // SAFETY: Sunbird stored the original's entry before the hook could run.
   let original: Encode = unsafe { mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
   let frames_in = usize::try_from(frames).unwrap_or(0);
   if encoder.is_null() || pcm.is_null() || !(1..=5760).contains(&frames_in) {
      // SAFETY: the arguments Discord passed.
      return unsafe { original(encoder, pcm, frames, out, max) };
   }
   // SAFETY: both fields are 32-bit ints inside the encoder, at the offsets
   // read from the code that reads them.
   let (channels, rate) = unsafe {
      let field = |at: usize| encoder.cast::<u8>().add(at).cast::<i32>().read_unaligned();
      (
         field(CHANNELS_AT.load(Ordering::Relaxed)),
         field(RATE_AT.load(Ordering::Relaxed)),
      )
   };
   // Only the call's own voice: 48 kHz, mono or stereo. Anything else passes
   // through.
   let channels = usize::try_from(channels).unwrap_or(0);
   if !(1..=2).contains(&channels) || rate != 48_000 {
      // SAFETY: the arguments Discord passed.
      return unsafe { original(encoder, pcm, frames, out, max) };
   }
   if !player::is_playing() {
      tick_hangover();
      // SAFETY: the arguments Discord passed.
      return unsafe { original(encoder, pcm, frames, out, max) };
   }
   // The audio thread never waits: a block that finds the buffer busy goes out
   // as it is.
   let Ok(mut block) = SCRATCH.try_lock() else {
      // SAFETY: the arguments Discord passed.
      return unsafe { original(encoder, pcm, frames, out, max) };
   };
   block.clear();
   // SAFETY: `pcm` holds `frames` frames of `channels` samples.
   block.extend_from_slice(unsafe { std::slice::from_raw_parts(pcm, frames_in * channels) });
   let state = player::mix(&mut block, channels);
   if state == Mixed::Ended {
      HANG.store(HANGOVER, Ordering::Relaxed);
   }
   // SAFETY: the same call with the mixed block in place of `pcm`.
   unsafe { original(encoder, block.as_ptr(), frames, out, max) }
}
