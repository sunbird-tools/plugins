//! Discord's flavour of Markdown.
//!
//! The rules follow the client's own grammar: what opens and closes a style,
//! which blocks may nest, and which newlines a block swallows.

mod emoji;
mod plain;
#[cfg(test)] mod tests;

pub use emoji::emoji_len;
pub use plain::{
   Names,
   plain,
};

/// A piece of formatted text.
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
   Text(String),
   Bold(Vec<Node>),
   Italic(Vec<Node>),
   Underline(Vec<Node>),
   Strike(Vec<Node>),
   Spoiler(Vec<Node>),
   Code(String),
   Block {
      lang: String,
      code: String,
   },
   Quote(Vec<Node>),
   Heading(u8, Vec<Node>),
   Small(Vec<Node>),
   List {
      start: Option<u64>,
      items: Vec<Vec<Node>>,
   },
   Link {
      url:   String,
      title: Option<String>,
      text:  Vec<Node>,
   },
   User(String),
   Role(String),
   Channel(String),
   /// A link to a channel or message, which Discord draws as a mention.
   Jump {
      channel: String,
      message: Option<String>,
   },
   Command {
      name: String,
   },
   Emoji {
      name:     String,
      id:       String,
      animated: bool,
   },
   Unicode(String),
   Time {
      secs:  i64,
      style: char,
   },
   Everyone,
   Here,
   Guide(String),
}

/// How much of the grammar applies.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Style {
   /// Message text: everything.
   Full,
   /// Embed titles, author names and the like: inline styles only.
   Inline,
}

#[derive(Clone, Copy)]
struct State {
   blocks: bool,
   quote:  bool,
   link:   bool,
   depth:  u8,
}

/// Deep enough for anything a person writes, and a stop for text made to
/// overflow the stack.
const DEPTH: u8 = 24;

/// Parses message text.
#[must_use]
pub fn parse(text: &str, style: Style) -> Vec<Node> {
   let state = State {
      blocks: style == Style::Full,
      quote:  false,
      link:   false,
      depth:  0,
   };
   run(text, state, true)
}

/// Whether a message is only emoji, few enough that Discord draws them large.
#[must_use]
pub fn jumbo(nodes: &[Node]) -> bool {
   let mut emoji = 0;
   for node in nodes {
      match node {
         Node::Emoji { .. } | Node::Unicode(_) => emoji += 1,
         Node::Text(text) if text.trim().is_empty() => {},
         _ => return false,
      }
   }
   (1..=30).contains(&emoji)
}

#[derive(Default)]
struct Writer {
   nodes: Vec<Node>,
   text:  String,
}

impl Writer {
   fn push(&mut self, node: Node) {
      self.flush();
      self.nodes.push(node);
   }

   fn flush(&mut self) {
      if !self.text.is_empty() {
         self.nodes.push(Node::Text(std::mem::take(&mut self.text)));
      }
   }
}

fn run(src: &str, state: State, mut line_start: bool) -> Vec<Node> {
   if state.depth > DEPTH {
      return vec![Node::Text(src.to_owned())];
   }
   let mut out = Writer::default();
   let inner = State {
      depth: state.depth + 1,
      ..state
   };
   let mut at = 0;
   while let Some(c) = src[at..].chars().next() {
      let rest = &src[at..];
      if line_start
         && state.blocks
         && let Some((node, len)) = block(rest, inner)
      {
         out.push(node);
         at += len;
         continue;
      }
      let before = src[..at].chars().next_back();
      if let Some((node, len)) = inline(rest, before, inner) {
         // A code block ends its line, so what follows may start a block again.
         line_start = matches!(node, Some(Node::Block { .. }));
         at += len;
         match node {
            Some(node) => out.push(node),
            None => out.text.push_str(&rest[1..len]),
         }
         if line_start && src[at..].starts_with('\n') {
            at += 1;
         }
         continue;
      }
      let keycap = c.is_ascii_digit() || matches!(c, '#' | '*');
      let emoji = if c.is_ascii() && !keycap {
         0
      } else {
         emoji_len(rest)
      };
      if emoji > 0 {
         out.push(Node::Unicode(rest[..emoji].to_owned()));
         at += emoji;
      } else {
         out.text.push(c);
         at += c.len_utf8();
      }
      line_start = c == '\n' || (line_start && c == ' ');
   }
   out.flush();
   out.nodes
}

/// A block that starts this line, and how many bytes it took.
fn block(rest: &str, state: State) -> Option<(Node, usize)> {
   let indent = rest.len() - rest.trim_start_matches(' ').len();
   let body = &rest[indent..];
   let line_len = body.find('\n').unwrap_or(body.len());
   let line = &body[..line_len];
   // The newline that ends a heading or a small line belongs to it.
   let took = indent + line_len + usize::from(line_len < body.len());

   if !state.quote {
      if let Some(quoted) = body.strip_prefix(">>> ") {
         let inner = run(
            quoted,
            State {
               quote: true,
               ..state
            },
            true,
         );
         return Some((Node::Quote(inner), rest.len()));
      }
      if body.starts_with("> ") {
         return Some(quote(rest, state));
      }
   }
   let one_line = State {
      blocks: false,
      ..state
   };
   let hashes = line.bytes().take_while(|b| *b == b'#').count();
   if (1..=3).contains(&hashes) && line[hashes..].starts_with(char::is_whitespace) {
      let title = line[hashes..].trim().trim_end_matches('#').trim_end();
      if !title.is_empty() {
         let level = u8::try_from(hashes).unwrap_or(3);
         return Some((Node::Heading(level, run(title, one_line, false)), took));
      }
   }
   if let Some(small) = line.strip_prefix("-# ") {
      let small = small.trim();
      if !small.is_empty() && !small.starts_with("-#") {
         return Some((Node::Small(run(small, one_line, false)), took));
      }
   }
   marker(line)?;
   list(rest, state)
}

fn quote(rest: &str, state: State) -> (Node, usize) {
   let mut text = String::new();
   let mut at = 0;
   while at < rest.len() {
      let end = rest[at..].find('\n').map_or(rest.len(), |end| at + end);
      let Some(line) = rest[at..end].trim_start_matches(' ').strip_prefix("> ") else {
         break;
      };
      if at > 0 {
         text.push('\n');
      }
      text.push_str(line);
      at = (end + 1).min(rest.len());
   }
   (
      Node::Quote(run(
         &text,
         State {
            quote: true,
            ..state
         },
         true,
      )),
      at,
   )
}

/// Reads a list marker: the number of an ordered one, and where the text
/// starts.
fn marker(line: &str) -> Option<(Option<u64>, usize)> {
   if line.starts_with("- ") || line.starts_with("* ") {
      return (!line[2..].trim().is_empty()).then_some((None, 2));
   }
   let digits = line.bytes().take_while(u8::is_ascii_digit).count();
   if digits == 0 || digits > 10 || !line[digits..].starts_with(". ") {
      return None;
   }
   (!line[digits + 2..].trim().is_empty()).then(|| (line[..digits].parse().ok(), digits + 2))
}

fn list(rest: &str, state: State) -> Option<(Node, usize)> {
   let base = rest.len() - rest.trim_start_matches(' ').len();
   let (start, _) = marker(&rest[base..])?;
   let mut items: Vec<String> = Vec::new();
   let mut at = 0;
   // Where the text of the current item starts, so its nested lines lose that
   // much indent.
   let mut inset = 0;
   while at < rest.len() {
      let end = rest[at..].find('\n').map_or(rest.len(), |end| at + end);
      let line = &rest[at..end];
      let indent = line.len() - line.trim_start_matches(' ').len();
      match marker(&line[indent..]) {
         Some((number, text)) if indent < base + 2 && indent + 1 >= base => {
            if number.is_some() != start.is_some() && !items.is_empty() {
               break;
            }
            inset = indent + text;
            items.push(line[inset..].to_owned());
         },
         _ if items.is_empty() => return None,
         // Deeper lines belong to the item above, whatever they are.
         _ if indent > base && !line.trim().is_empty() => {
            let item = items.last_mut()?;
            item.push('\n');
            item.push_str(&line[indent.min(inset)..]);
         },
         _ => break,
      }
      at = (end + 1).min(rest.len());
   }
   let items = items.iter().map(|item| run(item, state, false)).collect();
   Some((Node::List { start, items }, at))
}

/// An inline piece at the start of `rest`. `None` inside the pair is an escaped
/// character.
fn inline(rest: &str, before: Option<char>, state: State) -> Option<(Option<Node>, usize)> {
   let some = |(node, len)| Some((Some(node), len));
   match rest.as_bytes()[0] {
      b'\\' => {
         let next = rest[1..].chars().next()?;
         (!next.is_ascii_alphanumeric() && !next.is_whitespace())
            .then(|| (None, 1 + next.len_utf8()))
      },
      b'`' => some(code(rest)?),
      b'*' | b'_' | b'~' | b'|' => some(styled(rest, before, state)?),
      b'<' => some(angle(rest)?),
      b'[' if !state.link => some(masked(rest, state)?),
      b'@' if rest.starts_with("@everyone") => some((Node::Everyone, 9)),
      b'@' if rest.starts_with("@here") => some((Node::Here, 5)),
      b'h' | b's' if !state.link && !before.is_some_and(char::is_alphanumeric) => {
         some(bare_url(rest)?)
      },
      _ => None,
   }
}

fn code(rest: &str) -> Option<(Node, usize)> {
   if let Some(body) = rest.strip_prefix("```")
      && let Some(end) = body.find("```")
      && !body[..end].trim().is_empty()
   {
      // More backticks than three belong to the code.
      let extra = body[end + 3..].bytes().take_while(|b| *b == b'`').count();
      let body = &body[..end + extra];
      let word = body
         .bytes()
         .take_while(|b| b.is_ascii_alphanumeric() || b"_+-.#".contains(b))
         .count();
      let (lang, code) = if word > 0 && body[word..].starts_with('\n') {
         (body[..word].to_lowercase(), &body[word + 1..])
      } else {
         (String::new(), body)
      };
      if !code.trim().is_empty() {
         let code = code.trim_matches('\n').to_owned();
         return Some((Node::Block { lang, code }, end + extra + 6));
      }
   }
   let ticks = rest.bytes().take_while(|b| *b == b'`').count();
   let fence = &rest[..ticks];
   let mut from = ticks;
   while let Some(found) = rest[from..].find(fence) {
      let open = from + found;
      let run = rest[open..].bytes().take_while(|b| *b == b'`').count();
      if run == ticks {
         let mut code = &rest[ticks..open];
         // The space that keeps a backtick apart from the fence isn't part of
         // the code.
         if code.starts_with(" `") {
            code = &code[1..];
         }
         if code.ends_with("` ") {
            code = &code[..code.len() - 1];
         }
         return Some((Node::Code(code.to_owned()), open + ticks));
      }
      from = open + run;
   }
   None
}

fn styled(rest: &str, before: Option<char>, state: State) -> Option<(Node, usize)> {
   let pair = |mark: &str, make: fn(Vec<Node>) -> Node| {
      let text = rest.strip_prefix(mark)?;
      let end = closing(text, mark)?;
      Some((make(run(&text[..end], state, false)), end + mark.len() * 2))
   };
   let italic = || {
      let mark = rest.chars().next()?;
      let text = &rest[1..];
      let wordy = |c: char| c.is_alphanumeric() || c == '_';
      if mark == '*' && text.starts_with(char::is_whitespace)
         || mark == '_' && before.is_some_and(wordy)
      {
         return None;
      }
      let end = single(text, mark)?;
      if mark == '_' && text[end + 1..].starts_with(wordy) {
         return None;
      }
      Some((Node::Italic(run(&text[..end], state, false)), end + 2))
   };
   if rest.starts_with('|') {
      return pair("||", Node::Spoiler);
   }
   if rest.starts_with('~') {
      return pair("~~", Node::Strike);
   }
   // `***a** b*` and `***a***` are bold inside italic.
   if (rest.starts_with("***") || rest.starts_with("___"))
      && let Some(found) = italic()
   {
      return Some(found);
   }
   pair("**", Node::Bold)
      .or_else(|| pair("__", Node::Underline))
      .or_else(italic)
}

/// Finds the double mark that closes a style, past escapes and code.
fn closing(text: &str, mark: &str) -> Option<usize> {
   let bytes = text.as_bytes();
   let mut at = 0;
   let mut may_hold_code = true;
   while at < bytes.len() {
      match bytes[at] {
         b'\\' => {
            at += 2;
            continue;
         },
         b'`' if may_hold_code => {
            if let Some((_, len)) = code(&text[at..]) {
               at += len;
               continue;
            }
            may_hold_code = false;
         },
         _ => {},
      }
      if at > 0 && bytes[at..].starts_with(mark.as_bytes()) {
         // `**a***` closes at the last pair, so an inner `*` can close too.
         let more = bytes[at + mark.len()..].first() == mark.as_bytes().first();
         if !(more && matches!(mark, "**" | "__")) {
            return Some(at);
         }
      }
      at += 1;
   }
   None
}

/// Finds the single `*` or `_` that closes an italic, skipping doubled ones.
fn single(text: &str, mark: char) -> Option<usize> {
   let bytes = text.as_bytes();
   let byte = mark as u8;
   let mut at = 0;
   let mut may_hold_code = true;
   while at < bytes.len() {
      match bytes[at] {
         b'\\' => at += 2,
         b'`' if may_hold_code => {
            match code(&text[at..]) {
               Some((_, len)) => at += len,
               None => {
                  may_hold_code = false;
                  at += 1;
               },
            }
         },
         found if found == byte => {
            let run = bytes[at..].iter().take_while(|b| **b == byte).count();
            let spaced = byte == b'*' && at > 0 && bytes[at - 1].is_ascii_whitespace();
            let end = at + run - 1;
            if run % 2 == 1 && end > 0 && !spaced {
               return Some(end);
            }
            at += run;
         },
         _ => at += 1,
      }
   }
   None
}

fn is_id(text: &str) -> bool {
   (15..=21).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())
}

/// Mentions, emoji, timestamps and links in `<…>`.
fn angle(rest: &str) -> Option<(Node, usize)> {
   let end = rest.find('>')?;
   let body = &rest[1..end];
   let id = |text: &str| is_id(text).then(|| text.to_owned());
   let node = if let Some(role) = body.strip_prefix("@&") {
      Node::Role(id(role)?)
   } else if let Some(user) = body.strip_prefix("@!").or_else(|| body.strip_prefix('@')) {
      Node::User(id(user)?)
   } else if let Some(channel) = body.strip_prefix('#') {
      Node::Channel(id(channel)?)
   } else if let Some(command) = body.strip_prefix('/') {
      let (name, command) = command.rsplit_once(':')?;
      id(command)?;
      Node::Command {
         name: name.to_owned(),
      }
   } else if let Some(time) = body.strip_prefix("t:") {
      let (secs, style) = time.split_once(':').unwrap_or((time, "f"));
      let mut chars = style.chars();
      let style = chars
         .next()
         .filter(|c| "tTdDfFsSR".contains(*c) && chars.next().is_none())?;
      let secs = secs
         .parse()
         .ok()
         .filter(|secs: &i64| secs.abs() <= 8_640_000_000_000)?;
      Node::Time { secs, style }
   } else if let Some(kind) = body.strip_prefix("id:") {
      if !["customize", "browse", "guide", "home"].contains(&kind) {
         return None;
      }
      Node::Guide(kind.to_owned())
   } else if let Some(emoji) = body.strip_prefix("a:").or_else(|| body.strip_prefix(':')) {
      let (name, emoji) = emoji.split_once(':')?;
      Node::Emoji {
         name:     name.to_owned(),
         id:       id(emoji)?,
         animated: body.starts_with('a'),
      }
   } else {
      if !safe_url(body) || body.contains(char::is_whitespace) {
         return None;
      }
      let shown = body
         .strip_prefix("mailto:")
         .or_else(|| body.strip_prefix("tel:"));
      let text = vec![Node::Text(shown.unwrap_or(body).to_owned())];
      Node::Link {
         url: body.to_owned(),
         title: None,
         text,
      }
   };
   Some((node, end + 1))
}

/// Links Discord opens. Anything else stays text, so an export never holds a
/// `javascript:` link.
#[must_use]
pub fn safe_url(url: &str) -> bool {
   [
      "https://",
      "http://",
      "discord://",
      "steam://",
      "mailto:",
      "tel:",
   ]
   .iter()
   .any(|scheme| {
      url.len() > scheme.len()
         && url.as_bytes()[..scheme.len()].eq_ignore_ascii_case(scheme.as_bytes())
   })
}

/// Finds the bracket that closes the one `text` starts with.
fn matching(text: &str, open: u8, close: u8) -> Option<usize> {
   let mut depth = 0_usize;
   let mut escaped = false;
   for (at, byte) in text.bytes().enumerate() {
      if escaped {
         escaped = false;
      } else if byte == b'\\' {
         escaped = true;
      } else if byte == open {
         depth += 1;
      } else if byte == close {
         depth = depth.checked_sub(1)?;
         if depth == 0 {
            return Some(at);
         }
      }
   }
   None
}

fn masked(rest: &str, state: State) -> Option<(Node, usize)> {
   let close = matching(rest, b'[', b']')?;
   let target = &rest[close + 1..];
   if !target.starts_with('(') {
      return None;
   }
   let end = matching(target, b'(', b')')?;
   let inside = target[1..end].trim();
   let (url, title) = match inside.split_once(char::is_whitespace) {
      Some((url, title)) => {
         let title = title.trim();
         let mark = title.chars().next().filter(|c| matches!(c, '"' | '\''))?;
         let title = title[1..].strip_suffix(mark)?;
         (url, Some(title.to_owned()))
      },
      None => (inside, None),
   };
   let url = url
      .strip_prefix('<')
      .and_then(|url| url.strip_suffix('>'))
      .unwrap_or(url);
   let label = &rest[1..close];
   if !safe_url(url) || label.trim().is_empty() {
      return None;
   }
   let text = run(
      label,
      State {
         link: true,
         blocks: false,
         ..state
      },
      false,
   );
   Some((
      Node::Link {
         url: url.to_owned(),
         title,
         text,
      },
      close + end + 2,
   ))
}

fn bare_url(rest: &str) -> Option<(Node, usize)> {
   if !["https://", "http://", "steam://"]
      .iter()
      .any(|scheme| rest.starts_with(scheme))
   {
      return None;
   }
   let mut len = rest
      .find(|c: char| c.is_whitespace() || c == '<')
      .unwrap_or(rest.len());
   // `||https://…||` and `**https://…**` end at their marks.
   for mark in ["||", "**", "~~"] {
      len = rest[..len].find(mark).unwrap_or(len);
   }
   loop {
      let url = &rest[..len];
      let last = url.chars().next_back()?;
      let balanced = url.matches(')').count() <= url.matches('(').count();
      if !".,:;\"'])".contains(last) || (last == ')' && balanced) {
         break;
      }
      len -= 1;
   }
   let url = &rest[..len];
   if url.split_once("://")?.1.is_empty() {
      return None;
   }
   let node = jump(url).unwrap_or_else(|| {
      Node::Link {
         url:   url.to_owned(),
         title: None,
         text:  vec![Node::Text(url.to_owned())],
      }
   });
   Some((node, len))
}

fn jump(url: &str) -> Option<Node> {
   let path = url.strip_prefix("https://")?;
   let host = ["discord.com", "ptb.discord.com", "canary.discord.com"];
   let path = host
      .iter()
      .find_map(|host| path.strip_prefix(host))?
      .strip_prefix("/channels/")?;
   let mut parts = path.trim_end_matches('/').split('/');
   let guild = parts.next().filter(|guild| is_id(guild) || *guild == "@me");
   let channel = parts.next().filter(|id| is_id(id));
   let message = parts.next();
   if guild.is_none() || parts.next().is_some() || message.is_some_and(|id| !is_id(id)) {
      return None;
   }
   Some(Node::Jump {
      channel: channel?.to_owned(),
      message: message.map(ToOwned::to_owned),
   })
}
