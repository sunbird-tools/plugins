//! A loaded module's executable code, and writing to it.

use std::ffi::c_void;

use crate::locate::Code;

unsafe extern "system" {
   fn GetModuleHandleW(name: *const u16) -> *mut c_void;
   fn GetCurrentProcess() -> *mut c_void;
   fn VirtualProtect(address: *mut c_void, size: usize, new: u32, old: *mut u32) -> i32;
   fn FlushInstructionCache(process: *mut c_void, address: *const c_void, size: usize) -> i32;
}

const EXECUTE_READ_WRITE: u32 = 0x40;
/// A section's flag for holding code.
const SECTION_EXECUTE: u32 = 0x2000_0000;

/// A module of this process, by its sections' addresses and lengths.
pub struct Module {
   pub base: usize,
   code:     Vec<(usize, usize)>,
}

/// The loaded module called `name`, if there is one.
pub fn find(name: &str) -> Option<Module> {
   let wide = name.encode_utf16().chain([0]).collect::<Vec<_>>();
   // SAFETY: a NUL-terminated UTF-16 string.
   let base = unsafe { GetModuleHandleW(wide.as_ptr()) } as usize;
   if base == 0 {
      return None;
   }
   // SAFETY: a loaded module starts with its DOS and NT headers, which stay
   // mapped.
   let header =
      |at: usize, len: usize| unsafe { std::slice::from_raw_parts((base + at) as *const u8, len) };
   let word = |bytes: &[u8], at: usize| {
      u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap_or_default())
   };
   let nt = word(header(0x3C, 4), 0) as usize;
   let nt_header = header(nt, 24);
   if &nt_header[..4] != b"PE\0\0" {
      return None;
   }
   let sections = usize::from(u16::from_le_bytes([nt_header[6], nt_header[7]]));
   let optional = usize::from(u16::from_le_bytes([nt_header[20], nt_header[21]]));
   let table = nt + 24 + optional;
   let code = (0..sections)
      .map(|index| header(table + index * 40, 40))
      .filter(|section| word(section, 36) & SECTION_EXECUTE != 0)
      .map(|section| (base + word(section, 12) as usize, word(section, 8) as usize))
      .collect();
   Some(Module { base, code })
}

impl Module {
   /// Its executable sections, as bytes.
   pub fn code(&self) -> Vec<Code<'_>> {
      self
         .code
         .iter()
         .map(|&(addr, len)| {
            Code {
               addr,
               // SAFETY: a section of a loaded module, which stays mapped while
               // this process runs.
               bytes: unsafe { std::slice::from_raw_parts(addr as *const u8, len) },
            }
         })
         .collect()
   }
}

/// Overwrites code at `addr` with `bytes`.
///
/// # Safety
///
/// `addr` is in a loaded module's code, and no thread runs those bytes while
/// they change.
pub unsafe fn write_code(addr: usize, bytes: &[u8]) -> Result<(), String> {
   let mut old = 0;
   // SAFETY: the caller's range, made writable for the copy.
   unsafe {
      if VirtualProtect(
         addr as *mut c_void,
         bytes.len(),
         EXECUTE_READ_WRITE,
         &raw mut old,
      ) == 0
      {
         return Err("can't make the code writable".to_owned());
      }
      std::ptr::copy_nonoverlapping(bytes.as_ptr(), addr as *mut u8, bytes.len());
      VirtualProtect(addr as *mut c_void, bytes.len(), old, &raw mut old);
      FlushInstructionCache(GetCurrentProcess(), addr as *const c_void, bytes.len());
   }
   Ok(())
}
