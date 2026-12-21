//! Formatted text as HTML.

use std::fmt::Write as _;

use super::{
   Esc,
   Icon,
   Kind,
   Page,
   name_font,
   place_icon,
   put,
};
use crate::{
   markdown::{
      self,
      Names as _,
      Node,
      Style,
   },
   model::{
      Emoji,
      User,
   },
};

/// How a colour reads in CSS.
pub(crate) fn hex(colour: u32) -> String {
   format!("#{:06x}", colour & 0xFF_FFFF)
}

/// The address of Discord's own drawing of an emoji.
pub(crate) fn emoji_url(emoji: &str) -> String {
   let joined = emoji.contains('\u{200d}');
   let codes: Vec<_> = emoji
      .chars()
      .filter(|c| joined || *c != '\u{fe0f}')
      .map(|c| format!("{:x}", u32::from(c)))
      .collect();
   format!(
      "https://cdn.jsdelivr.net/gh/jdecked/twemoji@17.0.2/assets/svg/{}.svg",
      codes.join("-")
   )
}

pub(crate) fn custom_emoji_url(id: &str, animated: bool, size: u16) -> String {
   let animated = if animated { "&animated=true" } else { "" };
   format!("https://cdn.discordapp.com/emojis/{id}.webp?size={size}{animated}")
}

impl Page<'_> {
   /// Message text with every kind of formatting.
   pub fn markup(&mut self, text: &str) {
      let nodes = markdown::parse(text, Style::Full);
      self.nodes(&nodes);
   }

   /// Message text, with the emoji large when there is nothing else.
   pub fn content(&mut self, text: &str) {
      let nodes = markdown::parse(text, Style::Full);
      if markdown::jumbo(&nodes) {
         self.out.push_str("<span class=\"jumbo\">");
         self.nodes(&nodes);
         self.out.push_str("</span>");
      } else {
         self.nodes(&nodes);
      }
   }

   /// Text that only takes inline styles, such as an embed's title.
   pub fn inline(&mut self, text: &str) {
      let nodes = markdown::parse(text, Style::Inline);
      self.nodes(&nodes);
   }

   /// Text squeezed onto one line, for reply and thread previews.
   pub fn preview(&mut self, text: &str) {
      let nodes = markdown::parse(text, Style::Full);
      self.flat(&nodes);
   }

   fn flat(&mut self, nodes: &[Node]) {
      for node in nodes {
         match node {
            Node::Text(text) => put!(self.out, "{}", Esc(&text.replace('\n', " "))),
            Node::Quote(inner) | Node::Heading(_, inner) | Node::Small(inner) => {
               self.flat(inner);
               self.out.push(' ');
            },
            Node::List { items, .. } => {
               for item in items {
                  self.out.push_str("• ");
                  self.flat(item);
                  self.out.push(' ');
               }
            },
            Node::Block { code, .. } => {
               put!(
                  self.out,
                  "<code class=\"in\">{}</code>",
                  Esc(&code.replace('\n', " "))
               );
            },
            Node::Bold(inner) => self.flat_in("strong", inner),
            Node::Italic(inner) => self.flat_in("em", inner),
            Node::Underline(inner) => self.flat_in("u", inner),
            Node::Strike(inner) => self.flat_in("s", inner),
            Node::Link { text, .. } => {
               self.out.push_str("<span class=\"link\">");
               self.flat(text);
               self.out.push_str("</span>");
            },
            _ => self.node(node),
         }
      }
   }

   fn flat_in(&mut self, tag: &str, inner: &[Node]) {
      put!(self.out, "<{tag}>");
      self.flat(inner);
      put!(self.out, "</{tag}>");
   }

   fn wrap(&mut self, tag: &str, inner: &[Node]) {
      put!(self.out, "<{tag}>");
      self.nodes(inner);
      put!(self.out, "</{tag}>");
   }

   fn nodes(&mut self, nodes: &[Node]) {
      for node in nodes {
         self.node(node);
      }
   }

   fn node(&mut self, node: &Node) {
      match node {
         Node::Text(text) => put!(self.out, "{}", Esc(text)),
         Node::Bold(inner) => self.wrap("strong", inner),
         Node::Italic(inner) => self.wrap("em", inner),
         Node::Underline(inner) => self.wrap("u", inner),
         Node::Strike(inner) => self.wrap("s", inner),
         Node::Spoiler(inner) => {
            self
               .out
               .push_str("<span class=\"sp hid\" role=\"button\" tabindex=\"0\"><span>");
            self.nodes(inner);
            self.out.push_str("</span></span>");
         },
         Node::Code(code) => put!(self.out, "<code class=\"in\">{}</code>", Esc(code)),
         Node::Block { lang, code } => self.code(lang, code),
         Node::Quote(inner) => {
            self.out.push_str("<div class=\"quote\"><blockquote>");
            self.nodes(inner);
            self.out.push_str("</blockquote></div>");
         },
         Node::Heading(level, inner) => {
            self.wrap(["h1", "h2", "h3"][usize::from(*level - 1) % 3], inner)
         },
         Node::Small(inner) => self.wrap("small", inner),
         Node::List { start, items } => self.list(*start, items),
         Node::Link { url, title, text } => {
            put!(
               self.out,
               "<a href=\"{}\" target=\"_blank\" rel=\"noreferrer\"",
               Esc(url)
            );
            if let Some(title) = title {
               put!(self.out, " title=\"{}\"", Esc(title));
            }
            self.out.push('>');
            self.nodes(text);
            self.out.push_str("</a>");
         },
         Node::User(id) => {
            match self.book.user(id) {
               Some(user) => {
                  let name = self.book.name(user);
                  let whose = self.whose(user);
                  put!(self.out, "<span class=\"at\"{whose}>@{}</span>", Esc(name));
               },
               None => {
                  put!(
                     self.out,
                     "<span class=\"at\">@{}</span>",
                     self.look.clock.lang.unknown_user()
                  )
               },
            }
         },
         Node::Role(id) => self.role(id),
         Node::Channel(id) => self.channel(id, None),
         Node::Jump { channel, message } => self.channel(channel, message.as_deref()),
         Node::Command { name } => put!(self.out, "<span class=\"at\">/{}</span>", Esc(name)),
         Node::Emoji { name, id, animated } => self.custom_emoji(id, name, *animated),
         Node::Unicode(emoji) => self.unicode_emoji(emoji),
         Node::Time { secs, style } => {
            let clock = &self.look.clock;
            let ms = secs.saturating_mul(1000);
            put!(
               self.out,
               "<span class=\"when\" title=\"{}\">{}</span>",
               Esc(&clock.full(ms)),
               Esc(&clock.markup(ms, *style, self.look.now))
            );
         },
         Node::Everyone => self.out.push_str("<span class=\"at\">@everyone</span>"),
         Node::Here => self.out.push_str("<span class=\"at\">@here</span>"),
         Node::Guide(kind) => {
            let name = self.book.names(&self.look.clock, 0).guide(kind);
            let icon = Icon(if matches!(kind.as_str(), "guide" | "home") {
               "guide"
            } else {
               "browse"
            });
            put!(self.out, "<span class=\"at\">{icon}{}</span>", Esc(&name));
         },
      }
   }

   fn code(&mut self, lang: &str, code: &str) {
      if lang == "ansi" {
         self.out.push_str("<pre><code class=\"ansi\">");
         ansi(code, &mut self.out);
      } else {
         self.out.push_str("<pre><code");
         if !lang.is_empty() {
            self.highlight = true;
            put!(self.out, " data-lang=\"{}\"", Esc(lang));
         }
         put!(self.out, ">{}", Esc(code));
      }
      self.out.push_str("</code></pre>");
   }

   fn list(&mut self, start: Option<u64>, items: &[Vec<Node>]) {
      match start {
         Some(start) => {
            // Wide numbers need room, or they stick out to the left.
            let last = start.saturating_add(items.len() as u64).saturating_sub(1);
            let chars = last.to_string().len();
            put!(self.out, "<ol start=\"{start}\" style=\"--chars:{chars}\">");
         },
         None => self.out.push_str("<ul>"),
      }
      for item in items {
         self.wrap("li", item);
      }
      self
         .out
         .push_str(if start.is_some() { "</ol>" } else { "</ul>" });
   }

   fn role(&mut self, id: &str) {
      let Some(role) = self.book.roles.get(id) else {
         put!(
            self.out,
            "<span class=\"at\">@{}</span>",
            self.look.clock.lang.unknown_role()
         );
         return;
      };
      let name = Esc(role.name.trim_start_matches('@'));
      match role.primary() {
         0 => put!(self.out, "<span class=\"at\">@{name}</span>"),
         colour => {
            put!(
               self.out,
               "<span class=\"at role\" style=\"--c:{}\">@{name}</span>",
               hex(colour)
            )
         },
      }
   }

   fn channel(&mut self, id: &str, message: Option<&str>) {
      let book = self.book;
      let own = (book.channel.id == id).then_some(&book.channel);
      let found = own.or_else(|| book.channels.get(id));
      let (title, icon) = found.map_or_else(
         || (self.look.clock.lang.unknown_channel().to_owned(), "text"),
         |channel| (book.channel_title(channel), place_icon(channel.place())),
      );
      let icon = Icon(icon);
      let name = Esc(&title);
      match message {
         Some(message) if own.is_some() => {
            let chat = Icon("chat");
            put!(
               self.out,
               "<a class=\"at\" href=\"#m{message}\">{icon}{name}<i class=\"sep\">›</i>{chat}</a>"
            );
         },
         Some(_) => {
            put!(
               self.out,
               "<span class=\"at\">{icon}{name}<i class=\"sep\">›</i>{}</span>",
               Icon("chat")
            )
         },
         None => put!(self.out, "<span class=\"at\">{icon}{name}</span>"),
      }
   }

   pub fn custom_emoji(&mut self, id: &str, name: &str, animated: bool) {
      let src = self.src(&custom_emoji_url(id, animated, 96), Kind::Emoji, name);
      let name = Esc(name);
      put!(
         self.out,
         "<img class=\"e\" alt=\":{name}:\" title=\":{name}:\" loading=\"lazy\"{src}>"
      );
   }

   pub fn unicode_emoji(&mut self, emoji: &str) {
      let src = self.src(&emoji_url(emoji), Kind::Emoji, "");
      put!(
         self.out,
         "<img class=\"e\" alt=\"{}\" loading=\"lazy\"{src}>",
         Esc(emoji)
      );
   }

   /// An emoji from a reaction, button or poll.
   pub fn emoji(&mut self, emoji: &Emoji) {
      let name = emoji.name.as_deref().unwrap_or_default();
      match emoji.id.as_deref() {
         Some(id) if id.bytes().all(|b| b.is_ascii_digit()) => {
            self.custom_emoji(id, name, emoji.animated);
         },
         _ if !name.is_empty() => self.unicode_emoji(name),
         _ => {},
      }
   }

   /// A name in its role's colour.
   pub fn name(&mut self, user: &User, tag: &str, prefix: &str) {
      let whose = self.whose(user);
      put!(self.out, "<{tag}{whose} class=\"name");
      let font = self.book.name_font(user);
      if name_font(font).is_some() {
         self.fonts.borrow_mut().insert(font);
         put!(self.out, " nf{font}");
      }
      if let Some(role) = self.book.colour_role(&user.id) {
         let colours = role.colors.as_ref();
         let second = colours.and_then(|colours| colours.secondary_color);
         let third = colours.and_then(|colours| colours.tertiary_color);
         let first = hex(role.primary());
         match (second, third) {
            (Some(second), third) => {
               let third = third.map_or_else(String::new, |third| format!("{},", hex(third)));
               put!(
                  self.out,
                  " grad\" style=\"color:{first};--g:{first},{},{third}{first}\"",
                  hex(second)
               );
            },
            _ => put!(self.out, "\" style=\"color:{first}\""),
         }
      } else {
         self.out.push('"');
      }
      put!(self.out, ">{prefix}{}</{tag}>", Esc(self.book.name(user)));
   }
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Ink {
   fg:        u8,
   bg:        u8,
   bold:      bool,
   italic:    bool,
   underline: bool,
}

/// Colours from terminal codes, which Discord draws in ```` ```ansi ````
/// blocks.
fn ansi(code: &str, out: &mut String) {
   let mut ink = Ink::default();
   let mut rest = code;
   while let Some(at) = rest.find("\u{1b}[") {
      ansi_run(&rest[..at], ink, out);
      rest = &rest[at + 2..];
      let len = rest
         .bytes()
         .take_while(|b| b.is_ascii_digit() || *b == b';')
         .count();
      if rest.as_bytes().get(len) == Some(&b'm') {
         for number in rest[..len].split(';') {
            match number.parse::<u8>().unwrap_or(0) {
               0 => ink = Ink::default(),
               1 => ink.bold = true,
               3 => ink.italic = true,
               4 => ink.underline = true,
               number @ (30..=37 | 90..=97) => ink.fg = number,
               39 => ink.fg = 0,
               number @ (40..=47 | 100..=107) => ink.bg = number,
               49 => ink.bg = 0,
               _ => {},
            }
         }
         rest = &rest[len + 1..];
      }
   }
   ansi_run(rest, ink, out);
}

fn ansi_run(text: &str, ink: Ink, out: &mut String) {
   if text.is_empty() || ink == Ink::default() {
      put!(out, "{}", Esc(text));
      return;
   }
   let mut classes = Vec::new();
   if ink.fg > 0 {
      classes.push(format!("f{}", ink.fg));
   }
   if ink.bg > 0 {
      classes.push(format!("b{}", ink.bg));
   }
   for (on, class) in [(ink.bold, "bo"), (ink.italic, "it"), (ink.underline, "un")] {
      if on {
         classes.push(class.to_owned());
      }
   }
   put!(
      out,
      "<span class=\"{}\">{}</span>",
      classes.join(" "),
      Esc(text)
   );
}
