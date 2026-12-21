//! Transcripts for other programs: text, JSON and CSV.

use std::fmt::Write as _;

use serde_json::{
   Value,
   json,
};

use crate::{
   book::Book,
   facts::{
      facts,
      handle,
   },
   html::system_text,
   lang::Lang,
   markdown::{
      Style,
      parse,
      plain,
   },
   model::{
      Channel,
      Message,
      snowflake_ms,
   },
   time::{
      Clock,
      iso,
      parse_iso,
   },
};

fn moment(message: &Message) -> i64 {
   parse_iso(&message.timestamp).unwrap_or_else(|| snowflake_ms(&message.id))
}

/// `Server > #channel`, or who a direct message is with.
#[must_use]
pub fn path(channel: &Channel, book: &Book) -> String {
   let title = book.channel_title(channel);
   let hash = channel.place().hash();
   match &book.guild {
      Some(guild) => format!("{} > {hash}{title}", guild.name),
      None => format!("{hash}{title}"),
   }
}

/// A message's words, with names in place of ids.
fn words(message: &Message, book: &Book, clock: &Clock, now: i64) -> String {
   if message.is_chat() {
      let text = plain(
         &parse(&message.content, Style::Full),
         &book.names(clock, now),
      );
      text.trim_end().to_owned()
   } else {
      system_text(message, book, clock.lang)
   }
}

/// Plain text, easy to read in any editor.
#[derive(Clone, Copy, Debug)]
pub struct Text {
   pub clock: Clock,
   pub now:   i64,
}

impl Text {
   const RULE: &str = "================================================================\n";

   /// The lines above a channel or thread.
   #[must_use]
   pub fn head(&self, channel: &Channel, book: &Book) -> String {
      let mut out = format!("{}{}\n", Self::RULE, path(channel, book));
      if let Some(topic) = channel
         .topic
         .as_deref()
         .filter(|topic| !topic.trim().is_empty())
      {
         let topic = plain(
            &parse(topic, Style::Inline),
            &book.names(&self.clock, self.now),
         );
         let _ = writeln!(out, "{}", topic.trim());
      }
      for fact in facts(channel, book, self.clock.lang) {
         let _ = writeln!(out, "{}: {}", fact.label, fact.value);
      }
      let _ = writeln!(
         out,
         "{}: {}",
         self.clock.lang.fact_exported(),
         self.clock.full(self.now)
      );
      out + Self::RULE + "\n"
   }

   #[must_use]
   pub fn messages(&self, messages: &[Message], book: &Book) -> String {
      let mut out = String::new();
      for message in messages {
         self.message(message, book, &mut out);
      }
      out
   }

   fn message(&self, message: &Message, book: &Book, out: &mut String) {
      let lang = self.clock.lang;
      let text = words(message, book, &self.clock, self.now);
      let stamp = self.clock.stamp(moment(message));
      if !message.is_chat() {
         let _ = writeln!(out, "[{stamp}] {text}\n");
         return;
      }
      let _ = write!(out, "[{stamp}] {}", book.name(&message.author));
      // Names change and repeat, ids don't.
      let who = [
         handle(&message.author),
         Some(message.author.id.clone()).filter(|id| !id.is_empty()),
      ];
      let who: Vec<_> = who.into_iter().flatten().collect();
      if !who.is_empty() {
         let _ = write!(out, " ({})", who.join(", "));
      }
      if message.edited_timestamp.is_some() {
         let _ = write!(out, " {}", lang.edited());
      }
      out.push('\n');
      if let Some(original) = message.reply_to() {
         let said = words(original, book, &self.clock, self.now);
         let said = said.lines().next().unwrap_or_default();
         let short: String = said.chars().take(100).collect();
         let _ = writeln!(out, "> {}: {short}", book.name(&original.author));
      }
      if !text.is_empty() {
         let _ = writeln!(out, "{text}");
      }
      for snapshot in &message.message_snapshots {
         let said = words(&snapshot.message, book, &self.clock, self.now);
         let _ = writeln!(out, "[{}] {said}", lang.forwarded());
         files(&snapshot.message, lang, out);
      }
      files(message, lang, out);
      for embed in &message.embeds {
         let parts = [&embed.title, &embed.description, &embed.url];
         let parts: Vec<_> = parts
            .into_iter()
            .flatten()
            .map(|part| part.trim())
            .collect();
         // A link's preview says nothing the link above didn't.
         if embed.kind == "rich" && !parts.is_empty() {
            let _ = writeln!(out, "[Embed] {}", parts.join("\n        "));
         }
         for field in &embed.fields {
            let _ = writeln!(
               out,
               "        {}: {}",
               field.name,
               field.value.replace('\n', " ")
            );
         }
      }
      if let Some(poll) = &message.poll {
         let _ = writeln!(
            out,
            "[{}] {}",
            lang.poll(),
            poll.question.text.as_deref().unwrap_or_default()
         );
         for answer in &poll.answers {
            let counts = poll
               .results
               .iter()
               .flat_map(|results| &results.answer_counts);
            let votes = counts
               .filter(|count| count.id == answer.answer_id)
               .map(|count| count.count)
               .sum();
            let name = answer.poll_media.text.as_deref().unwrap_or_default();
            let _ = writeln!(out, "  - {name} ({})", lang.votes(votes));
         }
      }
      if !message.reactions.is_empty() {
         let _ = writeln!(out, "{}", reactions(message));
      }
      out.push('\n');
   }
}

fn files(message: &Message, lang: Lang, out: &mut String) {
   for file in &message.attachments {
      let _ = writeln!(
         out,
         "[{}] {} {}",
         lang.attachment(),
         file.filename,
         file.url
      );
   }
   for sticker in &message.sticker_items {
      let _ = writeln!(out, "[{}] {}", lang.sticker(), sticker.name);
   }
}

/// `👍 3, :party: 1`
fn reactions(message: &Message) -> String {
   let each = message.reactions.iter().map(|reaction| {
      let name = reaction.emoji.name.as_deref().unwrap_or("?");
      let count = reaction.count.max(reaction.burst_count);
      if reaction.emoji.id.is_some() {
         format!(":{name}: {count}")
      } else {
         format!("{name} {count}")
      }
   });
   each.collect::<Vec<_>>().join(", ")
}

/// A table with one message in each row.
#[derive(Clone, Copy, Debug)]
pub struct Csv {
   pub clock: Clock,
   pub now:   i64,
}

impl Csv {
   /// The mark that makes Excel read UTF-8, and the column names.
   #[must_use]
   pub const fn head() -> &'static str {
      "\u{feff}ID,ServerID,Server,ChannelID,Channel,Date,AuthorID,Author,Username,Content,\
       Attachments,Reactions,ReplyTo\r\n"
   }

   #[must_use]
   pub fn messages(&self, messages: &[Message], channel: &Channel, book: &Book) -> String {
      let title = book.channel_title(channel);
      let (guild_id, guild) = book
         .guild
         .as_ref()
         .map_or(("", ""), |guild| (guild.id.as_str(), guild.name.as_str()));
      let mut out = String::new();
      for message in messages {
         let urls: Vec<_> = message
            .attachments
            .iter()
            .map(|file| file.url.as_str())
            .collect();
         let reply = message
            .message_reference
            .as_ref()
            .filter(|from| from.kind == 0);
         let cells = [
            &message.id,
            guild_id,
            guild,
            &channel.id,
            &title,
            &iso(moment(message)),
            &message.author.id,
            book.name(&message.author),
            &message.author.username,
            &words(message, book, &self.clock, self.now),
            &urls.join(" "),
            &reactions(message),
            reply
               .and_then(|from| from.message_id.as_deref())
               .unwrap_or_default(),
         ];
         for (at, cell) in cells.into_iter().enumerate() {
            if at > 0 {
               out.push(',');
            }
            csv_cell(cell, &mut out);
         }
         out.push_str("\r\n");
      }
      out
   }
}

/// Quotes a cell where needed. Spreadsheets run cells that look like formulas,
/// so those start with an apostrophe.
fn csv_cell(text: &str, out: &mut String) {
   let formula = text.starts_with(['=', '+', '-', '@', '\t', '\r']);
   if !formula && !text.contains([',', '"', '\n', '\r']) {
      out.push_str(text);
      return;
   }
   out.push('"');
   if formula {
      out.push('\'');
   }
   out.push_str(&text.replace('"', "\"\""));
   out.push('"');
}

/// Discord's own objects, each message as the API returned it.
#[derive(Clone, Debug, Default)]
pub struct Json {
   messages: bool,
   threads:  bool,
}

impl Json {
   #[must_use]
   pub fn open(&mut self, guild: &Value, channel: &Value, now: i64) -> String {
      self.messages = false;
      self.threads = false;
      let exported = json!(iso(now));
      format!(
         "{{\n\"exported_at\": {exported},\n\"guild\": {guild},\n\"channel\": \
          {channel},\n\"messages\": ["
      )
   }

   #[must_use]
   pub fn page(&mut self, messages: &[Value]) -> String {
      let mut out = String::new();
      for message in messages {
         out.push_str(if self.messages { ",\n" } else { "\n" });
         self.messages = true;
         let _ = write!(out, "{message}");
      }
      out
   }

   #[must_use]
   pub const fn end_channel(&self) -> &'static str {
      "\n],\n\"threads\": ["
   }

   #[must_use]
   pub fn open_thread(&mut self, thread: &Value) -> String {
      let comma = if self.threads { "," } else { "" };
      self.threads = true;
      self.messages = false;
      format!("{comma}\n{{\"channel\": {thread},\n\"messages\": [")
   }

   #[must_use]
   pub const fn close_thread(&self) -> &'static str {
      "\n]}"
   }

   #[must_use]
   pub const fn close(&self) -> &'static str {
      "\n]\n}\n"
   }
}

#[cfg(test)]
mod tests {
   use super::*;
   use crate::sample::Sample;

   fn clock() -> Clock {
      Clock {
         offset:  |_| 0,
         lang:    Lang::En,
         hours24: false,
         british: false,
      }
   }

   #[test]
   fn text_names_everyone() {
      let sample = Sample::load();
      let text = Text {
         clock: clock(),
         now:   sample.now,
      };
      let out = text.head(&sample.book.channel, &sample.book)
         + &text.messages(&sample.messages, &sample.book);
      assert!(out.contains("Sample Server > #showcase"));
      assert!(out.contains("Milo just slid into the server."));
      assert!(!out.contains("<@"), "a mention kept its id");
      assert!(out.contains(&format!(
         "Server ID: {}",
         sample.book.guild.as_ref().unwrap().id
      )));
      assert!(out.contains(&format!("Channel ID: {}", sample.book.channel.id)));
   }

   #[test]
   fn json_stays_json() {
      let mut json = Json::default();
      let page = [
         json!({"id": "1", "content": "a \"b\"\n"}),
         json!({"id": "2"}),
      ];
      let mut out = json.open(&Value::Null, &json!({"id": "9"}), 0);
      out += &json.page(&page[..1]);
      out += &json.page(&page[1..]);
      out += json.end_channel();
      for id in ["7", "8"] {
         out += &json.open_thread(&json!({"id": id}));
         out += &json.page(&page);
         out += json.close_thread();
      }
      out += json.close();
      let read: Value = serde_json::from_str(&out).unwrap();
      assert_eq!(read["messages"].as_array().unwrap().len(), 2);
      assert_eq!(read["threads"][1]["messages"][1]["id"], "2");
   }

   #[test]
   fn cells_are_quoted_and_never_run() {
      let cell = |text: &str| {
         let mut out = String::new();
         csv_cell(text, &mut out);
         out
      };
      assert_eq!(cell("plain"), "plain");
      assert_eq!(cell("a, \"b\"\nc"), "\"a, \"\"b\"\"\nc\"");
      assert_eq!(cell("=1+1"), "\"'=1+1\"");
   }

   #[test]
   fn every_row_has_every_column() {
      let sample = Sample::load();
      let csv = Csv {
         clock: clock(),
         now:   sample.now,
      };
      let out = csv.messages(&sample.messages, &sample.book.channel, &sample.book);
      let mut quoted = false;
      let (mut rows, mut commas) = (0, 0);
      for c in out.chars() {
         match c {
            '"' => quoted = !quoted,
            ',' if !quoted => commas += 1,
            '\r' if !quoted => {
               assert_eq!(commas, 12, "row {rows}");
               (rows, commas) = (rows + 1, 0);
            },
            _ => {},
         }
      }
      assert_eq!(rows, sample.messages.len());
      assert_eq!(Csv::head().matches(',').count(), 12);
   }
}
