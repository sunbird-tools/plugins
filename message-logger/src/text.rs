//! Text handling that needs nothing from Discord: ignore lists, placeholder
//! content and the markup around kept versions.

/// Whether `id` is in `list`, IDs separated by commas or spaces.
pub fn listed(list: &str, id: Option<u64>) -> bool {
   id.is_some_and(|id| {
      let id = id.to_string();
      list
         .split(|c: char| c == ',' || c.is_ascii_whitespace())
         .any(|value| value == id)
   })
}

/// Whether `content` shows nothing: only whitespace and formatting marks.
pub fn blank(content: &str) -> bool {
   content
      .chars()
      .all(|c| c.is_whitespace() || matches!(c, '*' | '_' | '~' | '`'))
}

/// `text` with Discord's markdown and token characters escaped, for names
/// shown as they are.
pub fn escape(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   for c in text.chars() {
      if "\\*_~|`<>[]#-:@".contains(c) {
         out.push('\\');
      }
      out.push(c);
   }
   out
}

/// `text` then `note`, on a line of its own after a heading, subtext or code
/// block, which would otherwise draw it in their style.
pub fn after(text: &str, note: &str) -> String {
   let last = text.lines().last().unwrap_or_default().trim();
   if last.starts_with('#') || last.starts_with("-# ") || last.ends_with("```") {
      format!("{text}\n{note}")
   } else {
      format!("{text} · {note}")
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn ignore_lists() {
      assert!(listed("1, 22\n333", Some(22)) && !listed("1, 22", Some(2)) && !listed("1", None));
   }

   #[test]
   fn blank_content() {
      assert!(blank("** **") && blank("") && !blank("**hi**"));
   }

   #[test]
   fn escaping() {
      assert_eq!(escape("a_b"), "a\\_b");
   }

   #[test]
   fn notes_follow_text() {
      assert_eq!(after("hi", "edited"), "hi · edited");
      assert_eq!(after("# hi", "edited"), "# hi\nedited");
   }
}
