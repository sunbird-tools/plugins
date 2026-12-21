use super::*;

/// The locator on a Discord executable from disk, as Sunbird's `sigscan
/// check` runs its own on each new build:
/// `DISCORD_EXE=<path> cargo test --release -- --ignored`.
/// `DISCORD_BUILD=2498` also checks the address in the build this was written
/// against (Phoenix 2498, Sunbird 0.8.1).
#[test]
#[ignore = "needs a Discord executable in DISCORD_EXE"]
fn locates_the_hover_bar_builder_in_discord() {
   let path = std::env::var("DISCORD_EXE").expect("DISCORD_EXE names a Discord executable");
   let data = std::fs::read(&path).expect("reading DISCORD_EXE");
   let file = phoenix_sigs::file::BinaryFile::parse(&path, &data).expect("parsing DISCORD_EXE");
   assert_eq!(file.machine(), phoenix_sigs::file::Machine::Aarch64);
   let index = Index::new(file.image(), Isa::Aarch64);
   let found = code::locate(&index).expect("found once");
   eprintln!("hover bar button builder at {found:#x}");
   if std::env::var("DISCORD_BUILD").is_ok_and(|build| build == "2498") {
      assert_eq!(found, 0x1_062B_9D1C);
   }
}

static PTR: u8 = 0;

/// Stands in for Phoenix's builder: kinds 1 and 3 with Shift, none without, and
/// flags that say which way it ran.
unsafe extern "C" fn fake(
   _state: *const c_void,
   shift: u32,
   copy_id: u32,
   no_bookmark: u32,
) -> Buttons {
   if shift & 1 != 0 {
      Buttons {
         extras: [8, &raw const PTR as usize, 2 + copy_id as usize],
         flags:  [1, 0, 1, 1, 1, no_bookmark as u8],
      }
   } else {
      Buttons {
         extras: [0, 1, 0],
         flags:  [0, 1, 1, 1, 0, 1],
      }
   }
}

#[test]
fn builds_the_shift_bar_either_way() {
   ORIGINAL.store(fake as *mut c_void, Ordering::Release);
   // SAFETY: `fake` has `Build`'s signature.
   let plain = unsafe { build(ptr::null(), 0, 1, 0) };
   assert_eq!(plain.extras, [8, &raw const PTR as usize, 3]);
   assert_eq!(plain.flags, [1, 0, 1, 1, 1, 0]);
   // SAFETY: as above.
   let held = unsafe { build(ptr::null(), 1, 0, 1) };
   assert_eq!(held.extras, [8, &raw const PTR as usize, 2]);
   assert_eq!(held.flags, [1, 0, 1, 1, 1, 1]);
}

const START: usize = 0x1004;

fn builder() -> Vec<u32> {
   // tbz w1, #0, +52 / six pairs of movz and strb / flags.
   let mut words = vec![0x3600_01A1];
   for kind in 2..=7 {
      words.extend([0x5280_0009 | kind << 5, 0x3900_03E9 | (kind * 2) << 10]);
   }
   words.extend((24..30).map(|offset| 0x3900_0269 | offset << 10));
   words
}

fn image(functions: &[&[u32]]) -> Image<'static> {
   use phoenix_hook::image::{
      Format,
      FunctionStarts,
      Segment,
   };

   let mut starts = vec![4_u8];
   let mut text = Vec::new();
   for function in functions {
      text.extend(function.iter().flat_map(|word| word.to_le_bytes()));
      starts.push(u8::try_from(function.len() * 4).unwrap());
   }
   Image {
      path:            String::new(),
      format:          Format::MachO,
      build_id:        None,
      function_starts: Some(FunctionStarts::new(0x2000, starts.len(), START - 4)),
      segments:        vec![
         Segment {
            addr:       START,
            bytes:      text.into(),
            executable: true,
            writable:   false,
         },
         Segment {
            addr:       0x2000,
            bytes:      starts.into(),
            executable: false,
            writable:   false,
         },
      ],
      eh_frame_hdr:    None,
      arm_exidx:       None,
      pdata:           None,
      pointer_width:   8,
      data_hits:       Default::default(),
   }
}

#[test]
fn requires_one_complete_function() {
   let words = builder();
   let find = |image: &Image<'_>| code::locate(&Index::new(image, Isa::Aarch64));
   assert_eq!(find(&image(&[&words])).unwrap(), START);
   assert!(find(&image(&[&words, &words])).is_err());
   let mut split = words.clone();
   split[1..].rotate_right(6);
   assert!(find(&image(&[&split[..9], &split[9..]])).is_err());
}

#[test]
fn rechecks_cached_entry_and_signature() {
   let words = builder();
   let valid = image(&[&words]);
   assert!(code::builder(&valid, START));
   for addr in [0, START + 1, START + 4, 0x2000, usize::MAX] {
      assert!(!code::builder(&valid, addr));
   }
   for index in 0..words.len() {
      let mut changed = words.clone();
      changed[index] = 0xD503_201F; // nop
      assert!(!code::builder(&image(&[&changed]), START), "{index}");
   }
}
