//! Finds emoji in text, so they can be drawn with Discord's own artwork.

/// How many bytes the emoji at the start of `text` takes, or 0.
#[must_use]
pub fn emoji_len(text: &str) -> usize {
   let mut chars = text.char_indices().peekable();
   let Some((_, first)) = chars.next() else {
      return 0;
   };
   if first.is_ascii_digit() || matches!(first, '#' | '*') {
      // Digits are text until the keycap behind them says otherwise.
      let cap = text[1..]
         .trim_start_matches('\u{fe0f}')
         .starts_with('\u{20e3}');
      return if cap {
         text.find('\u{20e3}').map_or(0, |at| at + 3)
      } else {
         0
      };
   }
   if is_flag(first) {
      return match chars.next() {
         Some((at, second)) if is_flag(second) => at + second.len_utf8(),
         _ => 0,
      };
   }
   let behind = &text[first.len_utf8()..];
   let selected = behind.starts_with('\u{fe0f}');
   let as_text = behind.starts_with('\u{fe0e}');
   if first.is_ascii() || as_text || !(is_emoji(first) || selected && is_symbol(first)) {
      return 0;
   }
   let mut end = first.len_utf8();
   while let Some((at, next)) = chars.next() {
      match next {
         // The emoji selector, a keycap, skin tones, and the tags in the flags
         // of England, Scotland and Wales.
         '\u{fe0f}' | '\u{20e3}' | '\u{1f3fb}'..='\u{1f3ff}' | '\u{e0020}'..='\u{e007f}' => {
            end = at + next.len_utf8();
         },
         // A joiner makes one emoji out of several.
         '\u{200d}' => {
            match chars.next() {
               Some((at, joined)) if is_emoji(joined) || is_symbol(joined) => {
                  end = at + joined.len_utf8();
               },
               _ => break,
            }
         },
         _ => break,
      }
   }
   end
}

const fn is_flag(c: char) -> bool {
   matches!(c, '\u{1f1e6}'..='\u{1f1ff}')
}

/// Characters drawn as emoji on their own.
const fn is_emoji(c: char) -> bool {
   matches!(c,
        '\u{1f300}'..='\u{1f64f}' | '\u{1f680}'..='\u{1f6ff}' | '\u{1f7e0}'..='\u{1f7eb}'
        | '\u{1f7f0}' | '\u{1f90c}'..='\u{1f93a}' | '\u{1f93c}'..='\u{1f945}'
        | '\u{1f947}'..='\u{1f9ff}' | '\u{1fa70}'..='\u{1faff}' | '\u{1f004}' | '\u{1f0cf}'
        | '\u{1f18e}' | '\u{1f191}'..='\u{1f19a}' | '\u{1f201}' | '\u{1f21a}' | '\u{1f22f}'
        | '\u{1f232}'..='\u{1f236}' | '\u{1f238}'..='\u{1f23a}' | '\u{1f250}' | '\u{1f251}'
        | '\u{231a}' | '\u{231b}' | '\u{23e9}'..='\u{23ec}' | '\u{23f0}' | '\u{23f3}'
        | '\u{25fd}' | '\u{25fe}' | '\u{2614}' | '\u{2615}' | '\u{2648}'..='\u{2653}'
        | '\u{267f}' | '\u{2693}' | '\u{26a1}' | '\u{26aa}' | '\u{26ab}' | '\u{26bd}'
        | '\u{26be}' | '\u{26c4}' | '\u{26c5}' | '\u{26ce}' | '\u{26d4}' | '\u{26ea}'
        | '\u{26f2}' | '\u{26f3}' | '\u{26f5}' | '\u{26fa}' | '\u{26fd}' | '\u{2705}'
        | '\u{270a}' | '\u{270b}' | '\u{2728}' | '\u{274c}' | '\u{274e}'
        | '\u{2753}'..='\u{2755}' | '\u{2757}' | '\u{2795}'..='\u{2797}' | '\u{27b0}'
        | '\u{27bf}' | '\u{2b1b}' | '\u{2b1c}' | '\u{2b50}' | '\u{2b55}' | '\u{2764}')
}

/// Symbols that only become emoji with the emoji selector behind them.
const fn is_symbol(c: char) -> bool {
   matches!(c,
        '\u{a9}' | '\u{ae}' | '\u{203c}' | '\u{2049}' | '\u{2122}' | '\u{2139}'
        | '\u{2194}'..='\u{21aa}' | '\u{2300}'..='\u{23ff}' | '\u{24c2}'
        | '\u{25aa}'..='\u{25fe}' | '\u{2600}'..='\u{27bf}' | '\u{2934}' | '\u{2935}'
        | '\u{2b05}'..='\u{2b55}' | '\u{3030}' | '\u{303d}' | '\u{3297}' | '\u{3299}'
        | '\u{1f170}'..='\u{1f251}' | '\u{1f300}'..='\u{1faff}')
}
