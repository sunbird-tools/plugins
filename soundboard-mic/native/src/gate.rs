//! Keeps Discord sending voice while a sound plays.
//!
//! Discord encodes every block of microphone audio but drops the packets unless
//! it hears the user speak. Where the voice frame handler reads whether they
//! do, this swaps in a stub that, while a sound plays, says they are: the
//! speaking flag is 1, and so is the frame's own flag for holding
//! a voice, which is what Discord sets itself on a real one. Forcing the first
//! alone doesn't send until the user has spoken once.

use std::{
   ffi::c_void,
   sync::{
      Mutex,
      PoisonError,
      atomic::{
         AtomicU8,
         Ordering,
      },
   },
};

use crate::{
   locate::{
      GATE_LENGTH,
      Gate,
   },
   module,
};

/// The stub reads this: 0 leaves Discord's own values, anything else forces
/// them.
static FORCE: AtomicU8 = AtomicU8::new(0);

/// What was patched, so unloading can put it back.
static PATCHED: Mutex<Option<(usize, [u8; GATE_LENGTH])>> = Mutex::new(None);

unsafe extern "system" {
   fn VirtualAlloc(address: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
}

const COMMIT_AND_RESERVE: u32 = 0x3000;
const EXECUTE_READ_WRITE: u32 = 0x40;

/// `jmp [rip + 0]`, whose 8 bytes after it hold the target.
const JUMP: [u8; 6] = [0xFF, 0x25, 0, 0, 0, 0];

/// Forces Discord's speaking checks while a sound plays.
pub fn set(on: bool) {
   FORCE.store(u8::from(on), Ordering::Relaxed);
}

/// The code the patch site jumps to. It runs the first instruction it replaced,
/// forces the two values when `force` holds a non-zero byte, runs the second,
/// and goes back after the site.
fn stub(gate: &Gate, force: usize) -> Vec<u8> {
   let mut code = Vec::new();
   // movzx reg, byte ptr [r12 + speaking]
   code.extend(&gate.original[..9]);
   // mov rax, force
   code.extend([0x48, 0xB8]);
   code.extend((force as u64).to_le_bytes());
   // cmp byte ptr [rax], 0
   code.extend([0x80, 0x38, 0x00]);
   // je past the next two instructions
   code.extend([0x74, 0x0D]);
   // mov reg, 1, for the register the flag was read into (r8 to r15)
   code.extend([0x41, 0xB8 + (gate.register & 7), 1, 0, 0, 0]);
   // mov byte ptr [rbp + voiced], 1
   code.extend([0xC6, 0x85]);
   code.extend(gate.voiced);
   code.push(1);
   // mov rax, qword ptr [r12 + state], which the flag's read above overwrote
   code.extend(&gate.original[9..]);
   code.extend(JUMP);
   code.extend(((gate.addr + GATE_LENGTH) as u64).to_le_bytes());
   code
}

/// Patches `gate` into the module's code.
///
/// # Safety
///
/// `gate` was located in this process's memory, which stays mapped.
pub unsafe fn install(gate: &Gate) -> Result<(), String> {
   // SAFETY: the 17 bytes were just read from there.
   let current = unsafe { std::slice::from_raw_parts(gate.addr as *const u8, GATE_LENGTH) };
   if current != gate.original {
      return Err("the code changed since it was located".to_owned());
   }
   let code = stub(gate, FORCE.as_ptr() as usize);
   // SAFETY: a fresh allocation of its own, which nothing else uses.
   let memory = unsafe {
      VirtualAlloc(
         std::ptr::null_mut(),
         code.len(),
         COMMIT_AND_RESERVE,
         EXECUTE_READ_WRITE,
      )
   }
   .cast::<u8>();
   if memory.is_null() {
      return Err("can't allocate the stub".to_owned());
   }
   // SAFETY: `memory` holds `code.len()` writable bytes.
   unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), memory, code.len()) };
   // `jmp [rip + 0]`, the stub's address, and a 3-byte nop to fill the 17.
   let mut jump = Vec::with_capacity(GATE_LENGTH);
   jump.extend(JUMP);
   jump.extend((memory as u64).to_le_bytes());
   jump.extend([0x0F, 0x1F, 0x00]);
   // SAFETY: the site is code Discord runs on its audio thread. A thread inside
   // the 17 bytes at that moment is the risk, and the site runs once per 20 ms
   // block of a call.
   unsafe { module::write_code(gate.addr, &jump) }?;
   *PATCHED.lock().unwrap_or_else(PoisonError::into_inner) = Some((gate.addr, gate.original));
   Ok(())
}

/// Puts back what `install` replaced.
pub fn remove() {
   let patched = PATCHED
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .take();
   if let Some((addr, original)) = patched {
      // SAFETY: the same bytes `install` read from this place.
      let _ = unsafe { module::write_code(addr, &original) };
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn gate() -> Gate {
      let mut original = [0; GATE_LENGTH];
      original[..9].copy_from_slice(&[0x45, 0x0F, 0xB6, 0x84, 0x24, 0x62, 0x0B, 0, 0]);
      original[9..].copy_from_slice(&[0x49, 0x8B, 0x84, 0x24, 0xB8, 0x07, 0, 0]);
      Gate {
         addr: 0x7000,
         original,
         voiced: [0xA0, 0x26, 0, 0],
         register: 8,
      }
   }

   #[test]
   fn the_stub_keeps_both_instructions_and_returns_after_the_site() {
      let stub = stub(&gate(), 0x1122_3344_5566_7788);
      assert_eq!(stub[..9], gate().original[..9]);
      // The force flag's address comes right after `mov rax`.
      assert_eq!(stub[9..11], [0x48, 0xB8]);
      assert_eq!(stub[11..19], 0x1122_3344_5566_7788_u64.to_le_bytes());
      // Skipping the forced stores jumps over exactly them.
      assert_eq!(stub[22..24], [0x74, 0x0D]);
      assert_eq!(stub[24..30], [0x41, 0xB8, 1, 0, 0, 0]);
      assert_eq!(stub[30..32], [0xC6, 0x85]);
      assert_eq!(stub[32..36], [0xA0, 0x26, 0, 0]);
      assert_eq!(stub[36], 1);
      assert_eq!(stub[37..45], gate().original[9..]);
      assert_eq!(stub[45..51], JUMP);
      assert_eq!(stub[51..59], (0x7000_u64 + 17).to_le_bytes());
      assert_eq!(stub.len(), 59);
   }

   #[test]
   fn the_stub_forces_the_register_the_flag_was_read_into() {
      let mut gate = gate();
      // movzx r11d, byte ptr [r12 + 0xc20]
      gate.original[..9].copy_from_slice(&[0x45, 0x0F, 0xB6, 0x9C, 0x24, 0x20, 0x0C, 0, 0]);
      gate.register = 11;
      let stub = stub(&gate, 0);
      assert_eq!(stub[24..30], [0x41, 0xBB, 1, 0, 0, 0]);
      assert_eq!(stub.len(), 59);
   }
}
