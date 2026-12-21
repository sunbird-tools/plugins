//! The same builder handles user, role and channel pills. Its channel path
//! supplies the image constructor and pushes the same inline box as a role dot.

use std::collections::BTreeSet;

use phoenix_sigs::index::{
   Index,
   Isa,
   Op,
   Step,
};

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize, Debug)]
pub struct Found {
   pub dot:   usize,
   pub pill:  usize,
   pub push:  usize,
   pub image: usize,
   pub emoji: usize,
}

fn one<T>(mut values: Vec<T>, what: &str) -> Result<T, String> {
   if values.len() != 1 {
      return Err(format!("{what}: found {} matches", values.len()));
   }
   values.pop().ok_or_else(|| what.to_owned())
}

fn bytes<'a>(ix: &'a Index<'_>, step: &Step) -> &'a [u8] {
   ix.image
      .read(step.at, usize::from(step.len))
      .unwrap_or_default()
}

fn emoji(ix: &Index<'_>) -> Result<usize, String> {
   let header = ix
      .literal(b"member-group-role-icon-image")
      .one("role icon")?;
   let mut found = BTreeSet::new();
   for target in header.calls() {
      let Ok(func) = ix.func(target) else { continue };
      if !(120..=640).contains(&func.size()) {
         continue;
      }
      let steps = func.steps();
      for (i, step) in steps.iter().enumerate() {
         // The icon helper scales the font size, then asks for a unicode
         // emoji image. An ARM outliner can set up the slice arguments.
         let scale = match ix.isa {
            Isa::Thumb2 => false,
            Isa::Aarch64 => bytes(ix, step) == 0x1E200900u32.to_le_bytes(),
            Isa::X86_64 { .. } => matches!(bytes(ix, step), [0xF3, 0x0F, 0x59, 0xC0..=0xC7]),
         };
         if !scale {
            continue;
         }
         for (j, call) in steps.iter().enumerate().skip(i + 1).take(8) {
            let Op::Call(to) = call.op else { continue };
            let ok = match ix.isa {
               Isa::Thumb2 => false,
               Isa::Aarch64 => {
                  matches!(steps[i + 1].op, Op::Offset {
                     reg:    8,
                     base:   31,
                     offset: 8,
                  }) && (j == i + 4 || (j == i + 3 && matches!(steps[i + 2].op, Op::Call(_))))
               },
               Isa::X86_64 { .. } => {
                  bytes(ix, &steps[j - 1]) == [0x0F, 0x28, 0xD8]
                     && steps
                        .get(j + 1)
                        .is_some_and(|s| bytes(ix, s).last() == Some(&0xFF))
               },
            };
            if ok {
               found.insert(to);
               break;
            }
         }
      }
   }
   one(found.into_iter().collect(), "unicode role image")
}

pub fn locate(ix: &Index<'_>) -> Result<Found, String> {
   let render = ix.literal(b"role-mention-dot").one("mention render")?;
   let sites = |key: &[u8]| {
      ix.text(key)
         .into_iter()
         .flat_map(|a| ix.loads_of(a..a + 1))
         .map(|(site, _)| site)
         .filter(|site| (render.start..render.end).contains(site))
         .collect::<Vec<_>>()
   };
   let dot = one(sites(b"role-mention-dot"), "dot")?;
   let label = one(sites(b"mention-pill"), "pill label")?;
   let calls = render.calls_at();

   let push = one(
      calls
         .iter()
         .filter_map(|&(site, to)| {
            if !(dot..label).contains(&site) {
               return None;
            }
            let f = ix.func(to).ok()?;
            (f.size() < 1024
               && f.head(48).iter().any(|s| {
                  matches!(
                     s.op,
                     Op::Load {
                        offset: 0x98,
                        size: 8,
                        ..
                     } | Op::Imm { value: 0x98, .. }
                  )
               }))
            .then_some(to)
         })
         .collect(),
      "inline box push",
   )?;
   let pill = one(
      calls
         .iter()
         .filter(|(site, _)| *site > label)
         .take(4)
         .filter_map(|&(_, to)| {
            let f = ix.func(to).ok()?;
            (f.size() > 1000 && f.calls().contains(&push)).then_some(to)
         })
         .collect::<BTreeSet<_>>()
         .into_iter()
         .collect(),
      "mention pill",
   )?;
   let steps = ix.func(pill)?.flat_steps();
   let arg = ix.isa.slot_arg(1).ok_or("no image kind argument")?;
   let image = one(
      steps
         .iter()
         .enumerate()
         .take(140)
         .filter_map(|(i, s)| {
            if !matches!(s.op, Op::Imm { reg, value: 6 } if reg == arg) {
               return None;
            }
            steps.get(i + 1..=i + 2)?.iter().find_map(|s| {
               match s.op {
                  Op::Call(to) => Some(to),
                  _ => None,
               }
            })
         })
         .collect(),
      "URL image",
   )?;
   let emoji = emoji(ix)?;
   let runs = render.steps();
   let stride = runs.iter().any(|s| {
      match ix.isa {
         Isa::Thumb2 => false,
         Isa::Aarch64 => matches!(s.op, Op::Offset { reg, base, offset: 0x50 } if reg == base),
         Isa::X86_64 { .. } => matches!(bytes(ix, s), [0x48..=0x4F, 0x83, 0xC0..=0xC7, 0x50]),
      }
   });
   if !stride
      || !runs.iter().any(|s| {
         matches!(
            s.op,
            Op::Load {
               offset: 0x38,
               size: 8,
               ..
            } | Op::LoadPair {
               offset: 0x38,
               size: 8,
               ..
            }
         )
      })
   {
      return Err("unknown mention layout".into());
   }
   let dot = one(ix.text(b"role-mention-dot"), "role dot label")?;
   Ok(Found {
      dot,
      pill,
      push,
      image,
      emoji,
   })
}

#[cfg(test)]
mod tests {
   use super::*;
   #[test]
   #[ignore = "needs a Discord executable in DISCORD_EXE"]
   fn locates_on_discord() {
      let path = std::env::var("DISCORD_EXE").unwrap();
      let data = std::fs::read(&path).unwrap();
      let file = phoenix_sigs::file::BinaryFile::parse(&path, &data).unwrap();
      let isa = if data.starts_with(b"MZ") {
         Isa::X86_64 { win64: true }
      } else {
         Isa::Aarch64
      };
      let index = Index::new(file.image(), isa);
      eprintln!("{:x?}", locate(&index).unwrap());
   }
}
