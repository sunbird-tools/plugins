//! The Shift test, stack pairs (button kind, shown) and return flags must
//! belong to one function. Recheck that shape even on a cache hit. The move of
//! the result pointer (x8) into x19 is outlined into a shared stub on 100825
//! and 101321, so the flag stores are matched by their offsets alone.

use phoenix_hook::{
   arm64::Insn,
   image::Image,
};
use phoenix_sigs::{
   Found,
   index::{
      Index,
      Isa,
      Native,
      Step,
      op,
   },
};

fn tests_shift(head: &[Step]) -> bool {
   head.iter().take(16).any(|step| {
      matches!(
         step.native,
         Native::Arm64(Insn::Tbz {
            rt: 1,
            bit: 0,
            nonzero: false,
            ..
         })
      )
   })
}

/// A button kind loaded into a W register and immediately stored on the stack.
fn kind(pair: &[Step]) -> Option<(u64, usize)> {
   let [load, store] = pair else { return None };
   match (load.native, store.native) {
      (
         Native::Arm64(Insn::MovZ {
            rd,
            imm,
            wide: false,
         }),
         Native::Arm64(Insn::Store {
            rt,
            rn: 31,
            offset,
            size: 1,
         }),
      ) if rd == rt => Some((imm, offset)),
      _ => None,
   }
}

fn kinds(steps: &[Step]) -> bool {
   steps.windows(2).take(97).enumerate().any(|(at, pair)| {
      let Some((2, first)) = kind(pair) else {
         return false;
      };
      let mut rest = &steps[at + 2..];
      (3..=7).all(|button| {
         let offset = first + (button - 2) * 2;
         let Some(next) = rest
            .windows(2)
            .take(6)
            .position(|pair| kind(pair) == Some((button as u64, offset)))
         else {
            return false;
         };
         rest = &rest[next + 2..];
         true
      })
   })
}

pub fn builder(image: &Image<'_>, addr: usize) -> bool {
   let Some((start, end)) = image.function_bounds(addr) else {
      return false;
   };
   if addr != start {
      return false;
   }
   let steps = op::decode(image, Isa::Aarch64, start, end);
   if !tests_shift(&steps) || !kinds(&steps) {
      return false;
   }
   // The six byte flags after the result's Vec, and no other byte stores to x19.
   let mut flags = 0_u8;
   for step in steps {
      if let Native::Arm64(Insn::Store {
         rn: 19,
         offset,
         size: 1,
         ..
      }) = step.native
      {
         if !(24..30).contains(&offset) {
            return false;
         }
         flags |= 1 << (offset - 24);
      }
   }
   flags == 0b11_1111
}

pub fn locate(ix: &Index<'_>) -> Found<usize> {
   let matches = ix
      .heads(16, tests_shift)
      .into_iter()
      .filter(|func| builder(ix.image, func.start))
      .map(|func| func.start)
      .collect::<Vec<_>>();
   match matches[..] {
      [target] => Ok(target),
      _ => {
         Err(format!(
            "the hover bar's button builder matched {} times",
            matches.len()
         ))
      },
   }
}
