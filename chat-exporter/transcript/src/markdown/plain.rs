//! Formatted text without its styles, for previews and plain files.

use std::fmt::Write as _;

use super::Node;

/// Names for the ids in mentions.
pub trait Names {
   fn user(&self, id: &str) -> String;
   fn role(&self, id: &str) -> String;
   fn channel(&self, id: &str) -> String;
   fn guide(&self, kind: &str) -> String;
   fn time(&self, secs: i64, style: char) -> String;
}

/// Writes nodes as text a person can read.
#[must_use]
pub fn plain(nodes: &[Node], names: &dyn Names) -> String {
   let mut out = String::new();
   write(nodes, names, &mut out);
   out
}

fn write(nodes: &[Node], names: &dyn Names, out: &mut String) {
   for node in nodes {
      // Writing to a string can't fail.
      let _ = match node {
         Node::Text(text) | Node::Code(text) | Node::Unicode(text) => out.write_str(text),
         Node::Bold(inner)
         | Node::Italic(inner)
         | Node::Underline(inner)
         | Node::Strike(inner)
         | Node::Spoiler(inner) => {
            write(inner, names, out);
            Ok(())
         },
         Node::Quote(inner) | Node::Heading(_, inner) | Node::Small(inner) => {
            write(inner, names, out);
            out.write_char('\n')
         },
         Node::Block { code, .. } => writeln!(out, "{code}"),
         Node::List { start, items } => {
            for (number, item) in (start.unwrap_or(0)..).zip(items) {
               let _ = match start {
                  Some(_) => write!(out, "{number}. "),
                  None => out.write_str("• "),
               };
               write(item, names, out);
               if !out.ends_with('\n') {
                  out.push('\n');
               }
            }
            Ok(())
         },
         Node::Link { url, text, .. } => {
            let from = out.len();
            write(text, names, out);
            if out[from..] == **url || url.ends_with(&out[from..]) {
               Ok(())
            } else {
               write!(out, " ({url})")
            }
         },
         Node::User(id) => write!(out, "@{}", names.user(id)),
         Node::Role(id) => write!(out, "@{}", names.role(id)),
         Node::Channel(id) | Node::Jump { channel: id, .. } => {
            write!(out, "#{}", names.channel(id))
         },
         Node::Command { name } => write!(out, "/{name}"),
         Node::Emoji { name, .. } => write!(out, ":{name}:"),
         Node::Time { secs, style } => out.write_str(&names.time(*secs, *style)),
         Node::Everyone => out.write_str("@everyone"),
         Node::Here => out.write_str("@here"),
         Node::Guide(kind) => out.write_str(&names.guide(kind)),
      };
   }
}
