//! The sound being played, and mixing it into a block of voice.

use std::sync::{
   Arc,
   Mutex,
   PoisonError,
};

use crate::decode::{
   Shared,
   Sound,
};

/// How loud a sound is mixed in, against the 1.0 of a full-scale voice.
const GAIN: f32 = 0.5;

struct Playing {
   sound: Arc<Shared>,
   rate:  u32,
   /// Where in the sound the next block starts, in its own samples. The
   /// fraction is for interpolating between two.
   at:    f64,
}

static PLAYING: Mutex<Option<Playing>> = Mutex::new(None);

fn playing() -> std::sync::MutexGuard<'static, Option<Playing>> {
   PLAYING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Starts `sound` from its beginning, replacing what plays.
pub fn start(sound: Sound) {
   *playing() = Some(Playing {
      sound: sound.shared,
      rate:  sound.rate,
      at:    0.0,
   });
}

/// Stops what plays. Returns whether anything did.
pub fn stop() -> bool {
   playing().take().is_some()
}

/// Whether a sound plays.
#[cfg(windows)]
pub fn is_playing() -> bool {
   playing().is_some()
}

/// What mixing a block did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mixed {
   /// Nothing plays.
   Idle,
   /// Added to the block, and more follows.
   Playing,
   /// Added to the block, and the sound is over.
   Ended,
}

/// Adds the sound to `block`, interleaved voice of `channels` at 48 kHz.
pub fn mix(block: &mut [f32], channels: usize) -> Mixed {
   let mut guard = playing();
   let Some(playing) = guard.as_mut() else {
      return Mixed::Idle;
   };
   let step = f64::from(playing.rate) / 48_000.0;
   let samples = playing.sound.lock();
   let mut ended = false;
   for frame in block.chunks_exact_mut(channels) {
      let index = playing.at as usize;
      let (Some(&from), Some(&to)) = (samples.get(index), samples.get(index + 1)) else {
         // Past what is decoded: over if that is all there will be, else wait
         // for more.
         ended = playing
            .sound
            .done
            .load(std::sync::atomic::Ordering::Acquire);
         break;
      };
      let fraction = (playing.at - index as f64) as f32;
      let sample = (from * (1.0 - fraction) + to * fraction) * GAIN;
      for out in frame {
         *out = (*out + sample).clamp(-1.0, 1.0);
      }
      playing.at += step;
   }
   drop(samples);
   if ended {
      *guard = None;
      Mixed::Ended
   } else {
      Mixed::Playing
   }
}

#[cfg(test)]
mod tests {
   use std::sync::{
      Mutex,
      atomic::AtomicBool,
   };

   use super::*;

   /// The tests share the one player, so they run one at a time.
   static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

   fn sound(samples: Vec<f32>, rate: u32, done: bool) -> Sound {
      Sound {
         shared: Arc::new(Shared {
            samples: Mutex::new(samples),
            done:    AtomicBool::new(done),
         }),
         rate,
      }
   }

   #[test]
   fn a_sound_is_added_to_the_voice_and_ends() {
      let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
      start(sound(vec![1.0; 5], 48_000, true));
      let mut block = [0.25_f32; 4];
      assert_eq!(mix(&mut block, 1), Mixed::Playing);
      assert_eq!(block, [0.75; 4]);
      // One more sample is left, and nothing follows it.
      let mut block = [0.0_f32; 4];
      assert_eq!(mix(&mut block, 1), Mixed::Ended);
      assert_eq!(block, [0.0; 4]);
      assert_eq!(mix(&mut block, 1), Mixed::Idle);
   }

   #[test]
   fn loud_voice_and_sound_are_clamped() {
      let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
      start(sound(vec![1.0; 8], 48_000, true));
      let mut block = [0.9_f32; 2];
      mix(&mut block, 1);
      assert_eq!(block, [1.0; 2]);
      stop();
   }

   #[test]
   fn stereo_gets_the_same_sample_in_both_channels() {
      let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
      start(sound(vec![1.0; 8], 48_000, true));
      let mut block = [0.0_f32; 4];
      mix(&mut block, 2);
      assert_eq!(block, [0.5; 4]);
      stop();
   }

   #[test]
   fn a_slower_sound_is_stretched_to_48_khz() {
      let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
      start(sound(vec![0.0, 2.0, 0.0, 0.0, 0.0], 24_000, true));
      let mut block = [0.0_f32; 4];
      mix(&mut block, 1);
      // Halfway between 0.0 and 2.0, then 2.0, then halfway back, times the
      // gain.
      assert_eq!(block, [0.0, 0.5, 1.0, 0.5]);
      stop();
   }

   #[test]
   fn an_undecoded_tail_waits_instead_of_ending() {
      let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
      let pending = sound(vec![1.0; 3], 48_000, false);
      let shared = Arc::clone(&pending.shared);
      start(pending);
      let mut block = [0.0_f32; 4];
      assert_eq!(mix(&mut block, 1), Mixed::Playing);
      assert_eq!(block, [0.5, 0.5, 0.0, 0.0]);
      shared.lock().extend([1.0; 8]);
      let mut block = [0.0_f32; 4];
      assert_eq!(mix(&mut block, 1), Mixed::Playing);
      assert_eq!(block, [0.5; 4]);
      stop();
   }
}
