//! The hover bar builder takes row state and three booleans (Shift, Copy ID,
//! no bookmark). Forcing just Shift lets Phoenix decide which buttons apply,
//! including when to replace More with Delete and hide quick reactions.

#![cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]

mod code;
#[cfg(test)] mod tests;

use std::{
   ffi::c_void,
   mem,
   panic::catch_unwind,
   ptr,
   sync::{
      Mutex,
      PoisonError,
      atomic::{
         AtomicPtr,
         Ordering,
      },
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::{
   Found,
   index::{
      Index,
      Isa,
      Parts,
   },
};

/// The [`Api`] version this library reads.
const ABI_VERSION: u32 = 1;

/// The prefix of `phoenix_runtime::native::Api` through the last field we use.
#[repr(C)]
pub struct Api {
   pub version:      u32,
   pub context:      usize,
   pub log:          unsafe extern "C" fn(context: usize, level: u32, text: *const u8, len: usize),
   pub hook: unsafe extern "C" fn(
      context: usize,
      target: *mut c_void,
      detour: *mut c_void,
      original: *mut *mut c_void,
   ) -> i32,
   pub unhook:       unsafe extern "C" fn(context: usize, target: *mut c_void) -> i32,
   pub query: unsafe extern "C" fn(
      context: usize,
      what: *const u8,
      len: usize,
      reply: Reply,
      slot: *mut c_void,
   ) -> i32,
   pub observe_draw: unsafe extern "C" fn(context: usize, callback: Option<DrawCallback>) -> i32,
   pub redraw:       unsafe extern "C" fn(context: usize),
   pub index:        unsafe extern "C" fn(context: usize) -> *const c_void,
   pub cached: unsafe extern "C" fn(
      context: usize,
      name: *const u8,
      len: usize,
      reply: Reply,
      slot: *mut c_void,
   ) -> i32,
   pub cache: unsafe extern "C" fn(
      context: usize,
      name: *const u8,
      len: usize,
      value: *const u8,
      value_len: usize,
   ) -> i32,
}

pub type Reply = unsafe extern "C" fn(slot: *mut c_void, bytes: *const u8, len: usize);
pub type DrawCallback = unsafe extern "C" fn(renderer: usize, entering: i32);

static STATUS: Mutex<String> = Mutex::new(String::new());
const KEY: &[u8] = b"hover_bar";

impl Api {
   fn log(&self, level: u32, message: &str) {
      // SAFETY: Sunbird reads the message only for this call.
      unsafe { (self.log)(self.context, level, message.as_ptr(), message.len()) };
   }

   fn target(&self, image: &Image<'_>) -> Found<usize> {
      let mut saved = Vec::<u8>::new();
      // SAFETY: Sunbird calls take_reply synchronously with this Vec's address.
      let known = unsafe {
         (self.cached)(
            self.context,
            KEY.as_ptr(),
            KEY.len(),
            take_reply,
            (&raw mut saved).cast(),
         )
      };
      if known == 0
         && let Ok(found) = serde_json::from_slice::<Found<usize>>(&saved)
      {
         let addr = found?;
         if code::builder(image, addr) {
            return Ok(addr);
         }
         self.log(
            1,
            "cached hover bar builder no longer matches, locating again",
         );
      }

      // SAFETY: Sunbird keeps its shared Parts for the process lifetime. The
      // index checks the image base and table version before borrowing them.
      let index = unsafe {
         let parts = (self.index)(self.context)
            .cast::<Parts>()
            .as_ref()
            .ok_or("Sunbird couldn't index Discord's code")?;
         Index::from_parts(image, Isa::Aarch64, parts)?
      };
      // Only a completed search can establish that this build has no match.
      let found = code::locate(&index);
      if let Ok(json) = serde_json::to_vec(&found) {
         // SAFETY: Sunbird copies both slices before returning.
         let result = unsafe {
            (self.cache)(
               self.context,
               KEY.as_ptr(),
               KEY.len(),
               json.as_ptr(),
               json.len(),
            )
         };
         if result != 0 {
            self.log(1, "Sunbird didn't save the hover bar locator");
         }
      }
      found
   }

   fn start(&self) -> Found<String> {
      let exe = std::env::current_exe().map_err(|err| err.to_string())?;
      // SAFETY: Discord's own executable stays mapped for the life of the process.
      let image = unsafe { Image::loaded() }
         .into_iter()
         .find(|image| std::path::Path::new(&image.path) == exe)
         .ok_or("Discord's executable isn't among the loaded images")?;
      let target = self.target(&image)?;
      // SAFETY: The builder passed the signature checks. Sunbird publishes
      // its trampoline to the static slot before installing the detour and
      // owns the hook until the plugin unloads.
      let status = unsafe {
         (self.hook)(
            self.context,
            ptr::with_exposed_provenance_mut(target),
            build as *mut c_void,
            ORIGINAL.as_ptr(),
         )
      };
      if status != 0 {
         return Err(format!("Sunbird refused the hover bar hook ({status})"));
      }
      let base = image
         .segments
         .iter()
         .map(|s| s.addr)
         .min()
         .unwrap_or(target);
      Ok(format!(
         "showing the Shift hover bar (builder at +{:#x})",
         target - base
      ))
   }
}

unsafe extern "C" fn take_reply(slot: *mut c_void, bytes: *const u8, len: usize) {
   if slot.is_null() || bytes.is_null() {
      return;
   }
   // SAFETY: target supplies an exclusive Vec and Sunbird passes len readable
   // bytes.
   unsafe {
      *slot.cast::<Vec<u8>>() = std::slice::from_raw_parts(bytes, len).to_vec();
   }
}

/// The hover bar's buttons, as the hooked function returns them through `x8`.
/// The final two bytes are padding and may be uninitialized.
#[repr(C)]
struct Buttons {
   /// A `Vec<u8>` of extra button kinds: capacity, pointer, length.
   extras: [usize; 3],
   /// Shift, quick reactions, two thread flags, Delete and More.
   flags:  [u8; 6],
}

const _: () = assert!(mem::size_of::<Buttons>() == 32);

type Build = unsafe extern "C" fn(
   state: *const c_void,
   shift: u32,
   copy_id: u32,
   no_bookmark: u32,
) -> Buttons;

/// The hooked function's original entry, which Sunbird writes before it
/// writes the jump.
static ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

/// Builds the hover bar as if Shift were held.
unsafe extern "C" fn build(
   state: *const c_void,
   _shift: u32,
   copy_id: u32,
   no_bookmark: u32,
) -> Buttons {
   // SAFETY: Sunbird stored the original's entry in `ORIGINAL` before the hook
   // could run.
   let original: Build = unsafe { mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
   // SAFETY: the arguments Phoenix passed, with Shift set, which the function
   // takes.
   unsafe { original(state, 1, copy_id, no_bookmark) }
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
   catch_unwind(|| {
      let (text, level, status) = match api.start() {
         Ok(text) => (text, 2, 0),
         Err(err) => (err, 0, -1),
      };
      api.log(level, &text);
      *STATUS.lock().unwrap_or_else(PoisonError::into_inner) = text;
      status
   })
   .unwrap_or_else(|_| {
      api.log(0, "hover bar initialization panicked");
      -1
   })
}

/// # Safety
///
/// `reply` and `slot` are the ones Sunbird passed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status(_arg: *const u8, _len: usize, reply: Reply, slot: *mut c_void) {
   let _ = catch_unwind(|| {
      let text = STATUS
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .clone();
      // SAFETY: Sunbird copies the message before returning.
      unsafe { reply(slot, text.as_ptr(), text.len()) };
   });
}
