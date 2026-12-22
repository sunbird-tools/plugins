//! Turns a sound's bytes (MP3, Ogg Vorbis, Ogg Opus or WAV) into mono `f32`
//! samples.
//!
//! Soundboard uploads are Ogg Opus. The pure Rust Opus decoder only runs about
//! three times faster than real time, so a sound would start more than a second
//! late if it were decoded first. This decodes the first 0.15 s, returns, and
//! keeps decoding the rest on another thread.

use std::{
   io::{
      Cursor,
      ErrorKind,
   },
   sync::{
      Arc,
      Mutex,
      PoisonError,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
};

use symphonia::core::{
   audio::SampleBuffer,
   codecs::{
      CODEC_TYPE_OPUS,
      CodecParameters,
      DecoderOptions,
   },
   errors::Error,
   formats::{
      FormatOptions,
      FormatReader,
   },
   io::MediaSourceStream,
   meta::MetadataOptions,
   probe::Hint,
};

/// A sound longer than this is cut off, in seconds. Soundboard sounds are at
/// most 5.2 s.
const MAX_SECONDS: usize = 60;

/// What decodes before a sound starts, in samples at 48 kHz (0.15 s).
const PREBUFFER: usize = 7_200;

/// Opus decodes at this rate.
const OPUS_RATE: u32 = 48_000;

/// Samples the decoding thread appends to and the player reads from.
pub struct Shared {
   pub samples: Mutex<Vec<f32>>,
   /// Set once decoding is over, and `samples` stops growing.
   pub done:    AtomicBool,
}

impl Shared {
   pub fn lock(&self) -> std::sync::MutexGuard<'_, Vec<f32>> {
      self.samples.lock().unwrap_or_else(PoisonError::into_inner)
   }
}

/// A sound that may still be decoding.
pub struct Sound {
   pub shared: Arc<Shared>,
   /// Samples per second.
   pub rate:   u32,
}

impl Sound {
   fn finished(samples: Vec<f32>, rate: u32) -> Self {
      Self {
         shared: Arc::new(Shared {
            samples: Mutex::new(samples),
            done:    AtomicBool::new(true),
         }),
         rate,
      }
   }
}

/// Marks `shared` done when dropped, so a decoder that panics can't leave a
/// sound unfinished.
struct Finish(Arc<Shared>);

impl Drop for Finish {
   fn drop(&mut self) {
      self.0.done.store(true, Ordering::Release);
   }
}

/// Opus read one packet at a time.
struct Opus {
   format:   Box<dyn FormatReader>,
   track:    u32,
   decoder:  opus_decoder::OpusDecoder,
   channels: usize,
   /// Room for one packet's output, at most 120 ms.
   frame:    Vec<f32>,
   /// Samples still to drop from the start, from the header's pre-skip.
   skip:     usize,
   /// Samples decoded so far, per channel.
   produced: usize,
}

impl Opus {
   /// `params` carry the `OpusHead` header: channels at byte 9, pre-skip at 10,
   /// mapping at 18. Only mono and stereo are supported (mapping family 0).
   fn new(
      format: Box<dyn FormatReader>,
      track: u32,
      params: &CodecParameters,
   ) -> Result<Self, String> {
      let head = params.extra_data.as_deref().ok_or("no OpusHead")?;
      if head.len() < 19 || &head[..8] != b"OpusHead" {
         return Err("unreadable OpusHead".to_owned());
      }
      let channels = usize::from(head[9]);
      if head[18] != 0 || !(1..=2).contains(&channels) {
         return Err(format!(
            "unsupported Opus (channels {channels}, mapping {})",
            head[18]
         ));
      }
      Ok(Self {
         format,
         track,
         decoder: opus_decoder::OpusDecoder::new(OPUS_RATE, channels)
            .map_err(|err| format!("can't create the Opus decoder: {err}"))?,
         channels,
         frame: vec![0.0; 5760 * channels],
         skip: usize::from(u16::from_le_bytes([head[10], head[11]])),
         produced: 0,
      })
   }

   /// Decodes the next packet onto `out`. False once there is nothing more.
   fn step(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
      loop {
         let packet = match self.format.next_packet() {
            Ok(packet) => packet,
            Err(Error::IoError(err)) if err.kind() == ErrorKind::UnexpectedEof => return Ok(false),
            Err(Error::ResetRequired) => return Ok(false),
            Err(err) => return Err(format!("can't read the sound: {err}")),
         };
         if packet.track_id() != self.track {
            continue;
         }
         // A damaged packet is skipped.
         let Ok(count) = self
            .decoder
            .decode_float(packet.buf(), &mut self.frame, false)
         else {
            continue;
         };
         for frame in self.frame[..count * self.channels].chunks(self.channels) {
            if self.skip > 0 {
               self.skip -= 1;
            } else {
               out.push(frame.iter().sum::<f32>() / self.channels as f32);
            }
         }
         self.produced += count;
         return Ok(self.produced < OPUS_RATE as usize * MAX_SECONDS);
      }
   }
}

/// Decodes `bytes`. Opus returns with its first part decoded, and the rest
/// follows; anything else is decoded whole.
pub fn decode(bytes: &[u8]) -> Result<Sound, String> {
   let source = MediaSourceStream::new(Box::new(Cursor::new(bytes.to_vec())), Default::default());
   let probed = symphonia::default::get_probe()
      .format(
         &Hint::new(),
         source,
         &FormatOptions::default(),
         &MetadataOptions::default(),
      )
      .map_err(|err| format!("unknown sound format: {err}"))?;
   let mut format = probed.format;
   let track = format.default_track().ok_or("the sound has no audio")?;
   let (id, params) = (track.id, track.codec_params.clone());
   if params.codec == CODEC_TYPE_OPUS {
      return stream_opus(Opus::new(format, id, &params)?);
   }
   let mut rate = params.sample_rate.unwrap_or(0);
   let mut decoder = symphonia::default::get_codecs()
      .make(&params, &DecoderOptions::default())
      .map_err(|err| format!("unsupported sound codec: {err}"))?;
   let mut samples = Vec::new();
   loop {
      let packet = match format.next_packet() {
         Ok(packet) => packet,
         Err(Error::IoError(err)) if err.kind() == ErrorKind::UnexpectedEof => break,
         Err(Error::ResetRequired) => break,
         Err(err) => return Err(format!("can't read the sound: {err}")),
      };
      if packet.track_id() != id {
         continue;
      }
      match decoder.decode(&packet) {
         Ok(buffer) => {
            let spec = *buffer.spec();
            rate = spec.rate;
            let channels = spec.channels.count().max(1);
            let mut interleaved = SampleBuffer::<f32>::new(buffer.capacity() as u64, spec);
            interleaved.copy_interleaved_ref(buffer);
            samples.extend(
               interleaved
                  .samples()
                  .chunks(channels)
                  .map(|frame| frame.iter().sum::<f32>() / channels as f32),
            );
         },
         // A damaged packet is skipped.
         Err(Error::DecodeError(_)) => {},
         Err(err) => return Err(format!("can't decode the sound: {err}")),
      }
      if rate > 0 && samples.len() > rate as usize * MAX_SECONDS {
         break;
      }
   }
   if samples.is_empty() || rate == 0 {
      return Err("the sound has no samples".to_owned());
   }
   Ok(Sound::finished(samples, rate))
}

fn stream_opus(mut opus: Opus) -> Result<Sound, String> {
   let mut first = Vec::new();
   let mut more = true;
   while more && first.len() < PREBUFFER {
      more = opus.step(&mut first)?;
   }
   if first.is_empty() {
      return Err("the sound has no samples".to_owned());
   }
   if !more {
      return Ok(Sound::finished(first, OPUS_RATE));
   }
   let shared = Arc::new(Shared {
      samples: Mutex::new(first),
      done:    AtomicBool::new(false),
   });
   let rest = Finish(Arc::clone(&shared));
   std::thread::spawn(move || {
      let rest = rest;
      loop {
         let mut chunk = Vec::new();
         let more = opus.step(&mut chunk).unwrap_or(false);
         rest.0.lock().extend_from_slice(&chunk);
         if !more {
            break;
         }
      }
   });
   Ok(Sound {
      shared,
      rate: OPUS_RATE,
   })
}

#[cfg(test)]
mod tests {
   use super::*;

   /// A 16-bit mono WAV of `samples`.
   fn wav(rate: u32, samples: &[i16]) -> Vec<u8> {
      let data = samples
         .iter()
         .flat_map(|s| s.to_le_bytes())
         .collect::<Vec<_>>();
      let mut out = b"RIFF".to_vec();
      out.extend((36 + data.len() as u32).to_le_bytes());
      out.extend(b"WAVEfmt ");
      out.extend(16_u32.to_le_bytes());
      out.extend([1, 0, 1, 0]);
      out.extend(rate.to_le_bytes());
      out.extend((rate * 2).to_le_bytes());
      out.extend([2, 0, 16, 0]);
      out.extend(b"data");
      out.extend((data.len() as u32).to_le_bytes());
      out.extend(data);
      out
   }

   #[test]
   fn a_wav_decodes_whole() {
      let sound = decode(&wav(44_100, &[0, 16_384, -16_384, 32_767])).unwrap();
      assert_eq!(sound.rate, 44_100);
      assert!(sound.shared.done.load(Ordering::Acquire));
      assert_eq!(sound.shared.lock()[..3], [0.0, 0.5, -0.5]);
   }

   #[test]
   fn bytes_that_are_no_sound_are_refused() {
      assert!(decode(b"not a sound at all, just text").is_err());
      assert!(decode(&[]).is_err());
   }

   #[test]
   fn a_thread_that_dies_still_finishes_the_sound() {
      let shared = Arc::new(Shared {
         samples: Mutex::new(Vec::new()),
         done:    AtomicBool::new(false),
      });
      let guard = Finish(Arc::clone(&shared));
      let thread = std::thread::spawn(move || {
         let _guard = guard;
         panic!("decoder bug");
      });
      assert!(thread.join().is_err());
      assert!(shared.done.load(Ordering::Acquire));
   }
}
