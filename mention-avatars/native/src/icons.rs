//! Inline images go through the same constructor and box insertion as
//! Phoenix's channel mentions. The host owns every image it builds.
use std::{
   collections::HashMap,
   ffi::c_void,
   mem::{
      MaybeUninit,
      transmute,
   },
   sync::{
      OnceLock,
      PoisonError,
      RwLock,
      atomic::{
         AtomicPtr,
         AtomicU64,
         Ordering,
      },
   },
};

use crate::locate::Found;

const SIZE: f32 = 16.0;
const DOT: &str = "role-mention-dot";

#[derive(Clone, Copy)]
enum Source {
   Url(&'static str),
   Emoji(&'static str),
}

#[derive(Default)]
struct Sources {
   roles:   HashMap<u64, Source>,
   avatars: HashMap<u64, Source>,
   // Inline labels can outlive a plugin reload. Only intern validated names.
   strings: std::collections::HashSet<&'static str>,
}

impl Sources {
   fn keep(&mut self, text: String) -> &'static str {
      if let Some(&old) = self.strings.get(text.as_str()) {
         return old;
      }
      let value: &'static str = Box::leak(text.into_boxed_str());
      self.strings.insert(value);
      value
   }

   fn update(&mut self, text: &str, roles: bool) -> usize {
      if roles {
         self.roles.clear();
      }
      let mut count = 0;
      for entry in text.split(',') {
         let Some((id, hash)) = entry.split_once(':') else {
            continue;
         };
         let Ok(id) = id.parse::<u64>() else { continue };
         let source = if roles && hash.starts_with('u') {
            let hex = &hash.as_bytes()[1..];
            if hex.is_empty() || hex.len() > 128 || !hex.len().is_multiple_of(2) {
               continue;
            }
            let Some(bytes) = hex
               .as_chunks::<2>()
               .0
               .iter()
               .map(|b| u8::from_str_radix(str::from_utf8(b).ok()?, 16).ok())
               .collect::<Option<Vec<_>>>()
            else {
               continue;
            };
            let Ok(emoji) = String::from_utf8(bytes) else {
               continue;
            };
            Source::Emoji(self.keep(emoji))
         } else {
            let url = if !roles && (hash.is_empty() || hash.starts_with('#')) {
               let index = hash
                  .strip_prefix('#')
                  .and_then(|n| n.parse::<u64>().ok())
                  .filter(|&n| n != 0)
                  .map_or((id >> 22) % 6, |n| n % 5);
               format!("https://cdn.discordapp.com/embed/avatars/{index}.png")
            } else {
               if hash.is_empty()
                  || hash.len() > 64
                  || !hash.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
               {
                  continue;
               }
               let path = if roles { "role-icons" } else { "avatars" };
               format!("https://cdn.discordapp.com/{path}/{id}/{hash}.webp?size=64")
            };
            Source::Url(self.keep(url))
         };
         if roles {
            self.roles.insert(id, source);
         } else {
            self.avatars.insert(id, source);
         }
         count += 1;
      }
      count
   }
}

static SOURCES: std::sync::LazyLock<RwLock<Sources>> = std::sync::LazyLock::new(RwLock::default);
static DRAWN: AtomicU64 = AtomicU64::new(0);
static FOUND: OnceLock<Found> = OnceLock::new();
static ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

pub fn set_icons(text: &str) -> usize {
   SOURCES
      .write()
      .unwrap_or_else(PoisonError::into_inner)
      .update(text, true)
}

pub fn set_avatars(text: &str) -> usize {
   SOURCES
      .write()
      .unwrap_or_else(PoisonError::into_inner)
      .update(text, false)
}

pub fn stats() -> String {
   format!("{} mention images drawn", DRAWN.load(Ordering::Relaxed))
}

pub fn install(found: Found) -> Result<(), String> {
   let api = crate::api().ok_or("Sunbird's API is gone")?;
   // A reload gets fresh maps. Labels already drawn still borrow their strings.
   {
      let mut sources = SOURCES.write().unwrap_or_else(PoisonError::into_inner);
      sources.avatars.clear();
      sources.roles.clear();
   }
   let found = FOUND.get_or_init(|| found);
   // SAFETY: locate verifies the builder and its calls. The static slot
   // outlives the detour and is populated before Sunbird publishes it.
   let rc = unsafe {
      (api.hook)(
         api.context,
         found.pill as *mut c_void,
         pill as *mut c_void,
         ORIGINAL.as_ptr(),
      )
   };
   if rc == 0 {
      Ok(())
   } else {
      Err("could not hook mention pills".into())
   }
}

// These values are moved through Phoenix, including inactive union fields.
// Returning a struct uses the platform's indirect result (rcx or x8).
#[repr(C)]
struct Text([MaybeUninit<u64>; 21]);
#[repr(C)]
struct Image([MaybeUninit<u64>; 4]);
#[repr(C)]
struct Inline {
   image:      Image,
   label:      [usize; 3],
   alt:        [usize; 3],
   id:         [usize; 3],
   offset:     usize,
   background: [u32; 5],
   size:       f32,
   gap:        f32,
   raise:      f32,
   baseline:   f32,
   radius:     f32,
}
const _: () = assert!(size_of::<Inline>() == 0x98 && size_of::<Text>() == 0xA8);

type Pill = unsafe extern "C" fn(*mut Text, *const usize, usize, usize, usize, usize) -> Text;
type Push = unsafe extern "C" fn(*mut Text, *mut Inline) -> Text;
type UrlImage = unsafe extern "C" fn(*const [usize; 3], u8, f32) -> Image;
type EmojiImage = unsafe extern "C" fn(*const u8, usize, f32) -> Image;

fn label(text: &'static str) -> [usize; 3] {
   [0x18, text.as_ptr() as usize, text.len()]
}

unsafe extern "C" fn pill(
   text: *mut Text,
   layout: *const usize,
   start: usize,
   end: usize,
   context: usize,
   style: usize,
) -> Text {
   // SAFETY: the original is published before dispatch, with the signature
   // above.
   let original: Pill = unsafe { transmute(ORIGINAL.load(Ordering::Acquire)) };
   if let Some(found) = FOUND.get()
      && !text.is_null()
      && !layout.is_null()
      && start < end
   {
      crate::guard((), || {
         // SAFETY: the builder owns this text and borrows the layout for this
         // range.
         unsafe { decorate(found, text, layout, start, end) }
      });
   }
   // SAFETY: all arguments are the caller's, including the possibly updated
   // text.
   unsafe { original(text, layout, start, end, context, style) }
}

unsafe fn decorate(found: &Found, text: *mut Text, layout: *const usize, start: usize, end: usize) {
   // SAFETY: the render scans its span slice (pointer and count), each
   // 0x50-byte span starting with its byte range. Only read the active ID.
   let (runs, len) = unsafe { (layout.add(7).read() as *const usize, layout.add(8).read()) };
   if runs.is_null() || len > 65536 {
      return;
   }
   let mut source = None;
   let mut user = false;
   for i in 0..len {
      // SAFETY: i is in the slice, and the first two words are the bounds.
      let run = unsafe { runs.add(i * 10) };
      // SAFETY: the range and kind are initialized for every span.
      let (lo, hi, kind) = unsafe {
         (
            run.read(),
            run.add(1).read(),
            run.add(2).cast::<u32>().read(),
         )
      };
      if lo != start || end > hi {
         continue;
      }
      let sources = SOURCES.read().unwrap_or_else(PoisonError::into_inner);
      // SAFETY: a user (6) stores its id immediately after the tag, a role
      // (7) after the role metadata. Other spans don't have those fields.
      source = unsafe {
         match kind {
            6 => {
               user = true;
               sources.avatars.get(&(run.add(3).read() as u64)).copied()
            },
            7 => sources.roles.get(&(run.add(4).read() as u64)).copied(),
            _ => None,
         }
      };
      break;
   }
   let Some(source) = source else { return };
   // SAFETY: the URL function clones the supplied string, and the emoji
   // constructor takes a UTF-8 slice. Both produce Phoenix's own image.
   let (image, name) = unsafe {
      match source {
         Source::Url(url) => {
            let make: UrlImage = transmute(found.image);
            (make(&[0, url.as_ptr() as usize, url.len()], 6, SIZE), url)
         },
         Source::Emoji(emoji) => {
            let make: EmojiImage = transmute(found.emoji);
            (make(emoji.as_ptr(), emoji.len(), SIZE), emoji)
         },
      }
   };
   // SAFETY: both constructors initialize the image discriminant.
   if unsafe { image.0[0].assume_init() } != 4 {
      return;
   }
   let mut item = Inline {
      image,
      label: label(name),
      alt: [0xFF, 0, 0],
      id: label(if user {
         "user-mention-avatar"
      } else {
         "role-mention-icon"
      }),
      offset: 0,
      background: [0; 5],
      size: SIZE,
      gap: 3.0,
      raise: 0.0,
      baseline: 3.2,
      radius: if user { SIZE / 2.0 } else { 0.0 },
   };
   // SAFETY: the text owns its optional box vector. A role dot just
   // inserted at index zero is a plain quad and owns no image resources.
   unsafe {
      let boxes = (*text).0[19].assume_init() as *mut usize;
      let dot = if !user && !boxes.is_null() && boxes.add(2).read() != 0 {
         let first = boxes.add(1).read() as *mut Inline;
         let id = std::ptr::addr_of!((*first).id);
         if (*first).image.0[0].assume_init() == 9
            && id.cast::<u8>().read() == 0x18
            && id.cast::<usize>().add(1).read() == found.dot
            && id.cast::<usize>().add(2).read() == DOT.len()
         {
            Some(first)
         } else {
            None
         }
      } else {
         None
      };
      if let Some(dot) = dot {
         dot.write(item)
      } else {
         let push: Push = transmute(found.push);
         text.write(push(text, &raw mut item));
      }
   }
   DRAWN.fetch_add(1, Ordering::Relaxed);
}
#[cfg(test)]
mod tests {
   use super::*;
   #[test]
   fn avatars_track_custom_and_both_default_formats() {
      let mut sources = Sources::default();
      assert_eq!(
         sources.update("1:a_abcd,2:#1234,4194304:,bad:x,3:invalid/path", false),
         3
      );
      for (id, end) in [
         (1, "/avatars/1/a_abcd.webp?size=64"),
         (2, "/embed/avatars/4.png"),
         (4194304, "/embed/avatars/1.png"),
      ] {
         assert!(matches!(sources.avatars[&id],Source::Url(url) if url.ends_with(end)));
      }
   }

   #[test]
   fn role_updates_replace_the_snapshot_and_ignore_malformed_emoji() {
      let mut sources = Sources::default();
      assert_eq!(sources.update("7:hash,8:uf09f8ea8,9:u123,10:uff", true), 2);
      assert!(matches!(sources.roles[&8], Source::Emoji("🎨")));
      sources.update("7:hash", true);
      assert_eq!(sources.roles.len(), 1);
      assert_eq!(sources.strings.len(), 2);
   }
}
