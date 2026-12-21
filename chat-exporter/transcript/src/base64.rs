//! Base64, for voice message waveforms and files kept inside the page.

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

#[must_use]
pub fn encode(bytes: &[u8]) -> String {
   let mut out = Vec::with_capacity(bytes.len().div_ceil(3) * 4);
   for chunk in bytes.chunks(3) {
      let part = |at: usize| u32::from(chunk.get(at).copied().unwrap_or(0));
      let bits = part(0) << 16 | part(1) << 8 | part(2);
      for place in 0..4 {
         out.push(if place <= chunk.len() {
            ALPHABET[(bits >> (18 - 6 * place) & 63) as usize]
         } else {
            b'='
         });
      }
   }
   // The alphabet is ASCII, so this never replaces anything.
   String::from_utf8(out).unwrap_or_default()
}

/// Decodes as far as the text is valid.
#[must_use]
pub fn decode(text: &str) -> Vec<u8> {
   let mut out = Vec::with_capacity(text.len() / 4 * 3);
   let (mut bits, mut held) = (0_u32, 0);
   for byte in text.bytes() {
      let value = match byte {
         b'A'..=b'Z' => byte - b'A',
         b'a'..=b'z' => byte - b'a' + 26,
         b'0'..=b'9' => byte - b'0' + 52,
         b'+' | b'-' => 62,
         b'/' | b'_' => 63,
         _ => break,
      };
      bits = bits << 6 | u32::from(value);
      held += 6;
      if held >= 8 {
         held -= 8;
         out.push((bits >> held & 255) as u8);
      }
   }
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn survives_the_round_trip() {
      for (plain, coded) in [
         ("", ""),
         ("f", "Zg=="),
         ("fo", "Zm8="),
         ("foo", "Zm9v"),
         ("foob", "Zm9vYg=="),
      ] {
         assert_eq!(encode(plain.as_bytes()), coded);
         assert_eq!(decode(coded), plain.as_bytes());
      }
      let all: Vec<u8> = (0..=255).collect();
      assert_eq!(decode(&encode(&all)), all);
   }
}
