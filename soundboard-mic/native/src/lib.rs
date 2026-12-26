//! Mixes a sound into the voice Discord sends, as the native library of the
//! `soundboard-mic` plugin.
//!
//! The plugin hands over a soundboard sound's bytes. The library plays it into
//! `opus_encode_float`'s input in `discord_media_core.dll` (`encode`), and
//! keeps Discord sending while it plays (`gate`), so the other people in the
//! call hear it as if it came from the microphone. Where each place is comes
//! from the code around it (`locate`), and a Discord build that doesn't match
//! leaves the library idle, so the plugin lets Discord's own soundboard play.

#![cfg(any(windows, test))]

mod decode;
#[cfg(windows)] mod encode;
#[cfg(windows)] mod gate;
mod locate;
#[cfg(windows)] mod module;
mod player;

#[cfg(windows)] pub use host::*;

#[cfg(windows)]
mod host {
   use std::{
      ffi::c_void,
      panic::{
         AssertUnwindSafe,
         catch_unwind,
      },
      sync::{
         OnceLock,
         atomic::{
            AtomicBool,
            Ordering,
         },
      },
      time::{
         Duration,
         Instant,
      },
   };

   use crate::{
      decode,
      encode,
      gate,
      locate,
      module,
      player,
   };

   /// The [`Api`] version this library reads.
   const ABI_VERSION: u32 = 1;

   /// The module whose code this patches.
   const MODULE: &str = "discord_media_core.dll";

   /// How long to wait for Discord to load it. It loads when the voice engine
   /// starts.
   const WAIT: Duration = Duration::from_secs(120);

   type Reply = unsafe extern "C" fn(slot: *mut c_void, bytes: *const u8, len: usize);

   /// The prefix of `phoenix_runtime::native::Api` through the last field we
   /// use.
   #[repr(C)]
   pub struct Api {
      pub version: u32,
      pub context: usize,
      pub log:     unsafe extern "C" fn(context: usize, level: u32, text: *const u8, len: usize),
      pub hook: unsafe extern "C" fn(
         context: usize,
         target: *mut c_void,
         detour: *mut c_void,
         original: *mut *mut c_void,
      ) -> i32,
      pub unhook:  unsafe extern "C" fn(context: usize, target: *mut c_void) -> i32,
   }

   /// What the library keeps of [`Api`] after `sunbird_native_init` returns:
   /// its functions stay valid until the plugin unloads.
   #[derive(Clone, Copy)]
   struct Host {
      context: usize,
      log:     unsafe extern "C" fn(usize, u32, *const u8, usize),
      hook:    unsafe extern "C" fn(usize, *mut c_void, *mut c_void, *mut *mut c_void) -> i32,
   }

   static HOST: OnceLock<Host> = OnceLock::new();

   /// Whether `opus_encode_float` is hooked, so a sound can play.
   static READY: AtomicBool = AtomicBool::new(false);

   /// Logs through Sunbird as the plugin: 0 error, 1 warn, 2 info.
   fn log(level: u32, text: &str) {
      if let Some(host) = HOST.get() {
         // SAFETY: Sunbird reads the text only for this call.
         unsafe { (host.log)(host.context, level, text.as_ptr(), text.len()) };
      }
   }

   /// Waits for the voice engine, locates what to patch, and patches it.
   fn start(host: Host) -> Result<String, String> {
      let began = Instant::now();
      let module = loop {
         if let Some(module) = module::find(MODULE) {
            break module;
         }
         if began.elapsed() > WAIT {
            return Err(format!("{MODULE} didn't load in {} s", WAIT.as_secs()));
         }
         std::thread::sleep(Duration::from_millis(500));
      };
      let found = Instant::now();
      let code = module.code();
      let encoder = locate::encoder(&code)?;
      let gate_site = locate::gate(&code);
      let located = found.elapsed();
      encode::prepare(&encoder);
      // SAFETY: the function matched `opus_encode_float`'s first instructions.
      // Sunbird publishes its trampoline to `ORIGINAL` before it writes the
      // jump, and owns the hook until the plugin unloads.
      let status = unsafe {
         (host.hook)(
            host.context,
            std::ptr::with_exposed_provenance_mut(encoder.addr),
            encode::detour as *mut c_void,
            encode::ORIGINAL.as_ptr(),
         )
      };
      if status != 0 {
         return Err(format!("Sunbird refused the hook ({status})"));
      }
      READY.store(true, Ordering::Release);
      let mut text = format!(
         "mixing into opus_encode_float at +{:#x}, located in {} ms",
         encoder.addr - module.base,
         located.as_millis()
      );
      // SAFETY: the site was located in this module's code, which stays mapped.
      match gate_site.and_then(|site| unsafe { gate::install(&site) }.map(|()| site.addr)) {
         Ok(at) => text.push_str(&format!("; speaking check at +{:#x}", at - module.base)),
         Err(err) => {
            log(
               1,
               &format!(
                  "the speaking check isn't patched, so sounds only send while you talk: {err}"
               ),
            );
         },
      }
      Ok(text)
   }

   /// # Safety
   ///
   /// `api` is null or points to Sunbird's versioned table for this call.
   #[unsafe(no_mangle)]
   pub unsafe extern "C" fn sunbird_native_init(api: *const Api) -> i32 {
      if api.is_null() {
         return -2;
      }
      // SAFETY: every host table begins with the version.
      if unsafe { (*api).version } != ABI_VERSION {
         return -3;
      }
      // SAFETY: a version 1 host supplies this prefix until init returns.
      let api = unsafe { &*api };
      let host = Host {
         context: api.context,
         log:     api.log,
         hook:    api.hook,
      };
      let _ = HOST.set(host);
      // The voice engine may not be loaded yet, so this waits on a thread of
      // its own.
      let spawned = std::thread::Builder::new()
         .name("soundboard-mic".to_owned())
         .spawn(move || {
            match catch_unwind(AssertUnwindSafe(|| start(host))) {
               Ok(Ok(text)) => log(2, &text),
               Ok(Err(err)) => log(0, &err),
               Err(_) => log(0, "starting panicked"),
            }
         });
      if spawned.is_ok() { 0 } else { -1 }
   }

   /// Puts back what the library patched. Sunbird takes its own hooks off.
   #[unsafe(no_mangle)]
   pub extern "C" fn sunbird_native_unload() {
      let _ = catch_unwind(|| {
         READY.store(false, Ordering::Release);
         player::stop();
         gate::set(false);
         gate::remove();
      });
   }

   /// Plays the sound in `arg` (the bytes of an MP3, Ogg or WAV file) and
   /// answers `ok` or why not.
   ///
   /// # Safety
   ///
   /// `arg` holds `len` readable bytes, and `reply` and `slot` are the ones
   /// Sunbird passed.
   #[unsafe(no_mangle)]
   pub unsafe extern "C" fn sunbird_soundboard_play(
      arg: *const u8,
      len: usize,
      reply: Reply,
      slot: *mut c_void,
   ) {
      let answer = catch_unwind(AssertUnwindSafe(|| {
         if !READY.load(Ordering::Acquire) {
            return Err("the voice engine isn't hooked".to_owned());
         }
         // SAFETY: Sunbird passes `len` readable bytes.
         let bytes = unsafe { std::slice::from_raw_parts(arg, len) };
         player::start(decode::decode(bytes)?);
         encode::cancel_hangover();
         gate::set(true);
         Ok(())
      }))
      .unwrap_or_else(|_| Err("playing panicked".to_owned()));
      let text = match answer {
         Ok(()) => "ok".to_owned(),
         Err(err) => err,
      };
      // SAFETY: Sunbird copies the text before returning.
      unsafe { reply(slot, text.as_ptr(), text.len()) };
   }
}
