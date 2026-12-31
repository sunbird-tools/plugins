//! Finds the two places this library patches in `discord_media_core.dll`.
//!
//! Each is matched by the instructions around it with the displacements left
//! open, so a build that moves a field still matches. The displacements are
//! read from the match, and a pattern that matches anywhere else, or nowhere,
//! leaves its feature off. There is no fallback to an offset seen on one build.

/// A run of executable memory and the address it sits at.
pub struct Code<'a> {
   pub addr:  usize,
   pub bytes: &'a [u8],
}

/// `opus_encode_float`: libopus's entry point, as the compiler lays out its
/// first instructions. The three displacements read `OpusEncoder`'s fields
/// `Fs`, `variable_duration` and `application`. `channels` follows
/// `application` in libopus's struct.
const ENCODER: &str = "48 89 5C 24 08 48 89 6C 24 10 48 89 74 24 18 57 48 83 EC 70 41 8B D8 49 8B \
                       E9 44 8B 89 ?? 00 00 00 48 8B FA 44 8B 81 ?? 00 00 00 48 8B F1 8B 49 ?? 8B \
                       D3";
/// Where `ENCODER` reads `Fs` and `application`.
const ENCODER_RATE: usize = 29;
const ENCODER_APPLICATION: usize = 48;

/// The voice frame handler reading whether the user is speaking:
///
/// ```text
/// movzx reg, byte ptr [r12 + speaking]   ; the 17 bytes replaced
/// mov   rax, qword ptr [r12 + state]
/// movzx ecx, byte ptr [rax + pending]
/// test  cl, cl
/// movzx r9d, byte ptr [rbp + voiced]     ; this frame holds a voice
/// ```
///
/// `reg` is one of r8d to r15d, whichever the compiler picked, and is read
/// from the match.
const GATE: &str = "45 0F B6 ?? 24 ?? ?? 00 00 49 8B 84 24 ?? ?? 00 00 0F B6 88 ?? ?? 00 00 84 C9 \
                    44 0F B6 8D ?? ?? 00 00";
/// The ModRM byte of the first instruction, which holds the register.
const GATE_MODRM: usize = 3;
/// The bytes the stub replaces.
pub const GATE_LENGTH: usize = 17;
/// Where `GATE` reads `voiced`.
const GATE_LOCAL: usize = 30;

/// `opus_encode_float` and the layout of the encoder it takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Encoder {
   pub addr:     usize,
   /// Offsets in `OpusEncoder` of `channels` and `Fs`, 32-bit ints.
   pub channels: usize,
   pub rate:     usize,
}

/// The patch site and what it needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gate {
   pub addr:     usize,
   /// The bytes at `addr` that the patch replaces.
   pub original: [u8; GATE_LENGTH],
   /// The displacement of the frame's `voiced` flag from `rbp`.
   pub voiced:   [u8; 4],
   /// The register, 8 to 15, that the speaking flag is read into.
   pub register: u8,
}

pub fn encoder(code: &[Code<'_>]) -> Result<Encoder, String> {
   let (addr, bytes) = unique(code, ENCODER, "opus_encode_float")?;
   let at = |offset: usize| {
      let word: [u8; 4] = bytes[offset..offset + 4].try_into().unwrap_or_default();
      u32::from_le_bytes(word) as usize
   };
   Ok(Encoder {
      addr,
      channels: usize::from(bytes[ENCODER_APPLICATION]) + 4,
      rate: at(ENCODER_RATE),
   })
}

pub fn gate(code: &[Code<'_>]) -> Result<Gate, String> {
   let (addr, bytes) = unique(code, GATE, "the speaking check")?;
   // `movzx reg, [r12 + disp32]`: mod 10 and a SIB byte, and a register other
   // than r12, which the next instruction reads.
   let modrm = bytes[GATE_MODRM];
   let register = (modrm >> 3) & 7;
   if modrm & 0xC7 != 0x84 || register == 4 {
      return Err("the speaking check reads into a register this doesn't handle".to_owned());
   }
   Ok(Gate {
      addr,
      original: bytes[..GATE_LENGTH]
         .try_into()
         .map_err(|_| "short match".to_owned())?,
      voiced: bytes[GATE_LOCAL..GATE_LOCAL + 4]
         .try_into()
         .map_err(|_| "short match".to_owned())?,
      register: 8 + register,
   })
}

/// The only place `pattern` matches in `code`, with the bytes it matched.
fn unique<'a>(code: &[Code<'a>], pattern: &str, what: &str) -> Result<(usize, &'a [u8]), String> {
   let pattern = parse(pattern);
   let mut found = Vec::new();
   for run in code {
      found.extend(matches(run.bytes, &pattern).into_iter().map(|at| {
         // SAFETY of the slice: `matches` only returns offsets with a whole
         // pattern after them.
         (run.addr + at, &run.bytes[at..at + pattern.len()])
      }));
   }
   match found[..] {
      [only] => Ok(only),
      _ => Err(format!("{what} matched {} times", found.len())),
   }
}

/// Hex bytes, with `??` for any byte.
fn parse(pattern: &str) -> Vec<Option<u8>> {
   pattern
      .split_whitespace()
      .map(|byte| u8::from_str_radix(byte, 16).ok())
      .collect()
}

/// Every offset in `code` where `pattern` matches.
fn matches(code: &[u8], pattern: &[Option<u8>]) -> Vec<usize> {
   let Some(first) = pattern.first().copied().flatten() else {
      return Vec::new();
   };
   let Some(last) = code.len().checked_sub(pattern.len()) else {
      return Vec::new();
   };
   (0..=last)
      .filter(|&at| code[at] == first)
      .filter(|&at| {
         pattern
            .iter()
            .zip(&code[at..])
            .all(|(want, &have)| want.is_none_or(|want| want == have))
      })
      .collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   fn bytes(pattern: &str, open: u8) -> Vec<u8> {
      parse(pattern)
         .into_iter()
         .map(|byte| byte.unwrap_or(open))
         .collect()
   }

   fn runs(code: &[u8]) -> Vec<Code<'_>> {
      vec![Code {
         addr:  0x1000,
         bytes: code,
      }]
   }

   /// Filler that holds no pattern.
   fn filler(len: usize) -> Vec<u8> {
      vec![0xCC; len]
   }

   #[test]
   fn encoder_reads_its_layout_from_the_match() {
      let mut function = bytes(ENCODER, 0);
      function[ENCODER_RATE] = 0x94;
      function[ENCODER_APPLICATION] = 0x70;
      let mut code = filler(100);
      code.extend(&function);
      code.extend(filler(50));
      assert_eq!(
         encoder(&runs(&code)),
         Ok(Encoder {
            addr:     0x1000 + 100,
            channels: 0x74,
            rate:     0x94,
         })
      );
   }

   #[test]
   fn encoder_follows_a_moved_layout() {
      let mut function = bytes(ENCODER, 0);
      function[ENCODER_RATE] = 0xA8;
      function[ENCODER_APPLICATION] = 0x78;
      let found = encoder(&runs(&function)).unwrap();
      assert_eq!((found.channels, found.rate), (0x7C, 0xA8));
   }

   #[test]
   fn gate_keeps_the_replaced_bytes_and_the_voiced_flag() {
      let mut site = bytes(GATE, 0);
      site[GATE_MODRM] = 0x84;
      site[5..7].copy_from_slice(&0x0B62_u16.to_le_bytes());
      site[30..32].copy_from_slice(&0x26A0_u16.to_le_bytes());
      let mut code = filler(7);
      code.extend(&site);
      let found = gate(&runs(&code)).unwrap();
      assert_eq!(found.addr, 0x1000 + 7);
      assert_eq!(found.original[..], site[..GATE_LENGTH]);
      assert_eq!(found.voiced, [0xA0, 0x26, 0, 0]);
      assert_eq!(found.register, 8);
   }

   #[test]
   fn gate_reads_the_register_the_compiler_picked() {
      let mut site = bytes(GATE, 0);
      // movzx r11d, byte ptr [r12 + 0xc20], as in a later build.
      site[GATE_MODRM] = 0x9C;
      assert_eq!(gate(&runs(&site)).unwrap().register, 11);
   }

   #[test]
   fn gate_refuses_a_form_it_cant_patch() {
      let mut site = bytes(GATE, 0);
      // r12 is the base the next instruction reads.
      site[GATE_MODRM] = 0xA4;
      assert!(gate(&runs(&site)).is_err());
      // A one-byte displacement is a different instruction length.
      site[GATE_MODRM] = 0x44;
      assert!(gate(&runs(&site)).is_err());
   }

   #[test]
   fn two_matches_or_none_leave_the_feature_off() {
      let site = bytes(GATE, 0);
      assert_eq!(
         gate(&runs(&filler(64))).unwrap_err(),
         "the speaking check matched 0 times"
      );
      let twice = [site.clone(), filler(3), site].concat();
      assert_eq!(
         gate(&runs(&twice)).unwrap_err(),
         "the speaking check matched 2 times"
      );
   }

   #[test]
   fn a_match_split_across_runs_is_not_one() {
      let site = bytes(GATE, 0);
      let (head, tail) = site.split_at(10);
      let code = [
         Code {
            addr:  0x1000,
            bytes: head,
         },
         Code {
            addr:  0x2000,
            bytes: tail,
         },
      ];
      assert!(gate(&code).is_err());
   }

   /// Discord's own copy, when this machine has one. Skipped elsewhere, like
   /// CI.
   #[test]
   fn installed_discord_matches_each_pattern_once() {
      let Some(path) = std::env::var_os("LOCALAPPDATA").map(|dir| {
         std::path::PathBuf::from(dir).join("DiscordPhoenix/app/discord_media_core.dll")
      }) else {
         return;
      };
      let Ok(file) = std::fs::read(path) else {
         return;
      };
      // The raw file holds the same instructions, which is all the patterns
      // look at.
      let code = runs(&file);
      assert!(encoder(&code).is_ok(), "{:?}", encoder(&code));
      assert!(gate(&code).is_ok(), "{:?}", gate(&code));
   }
}
