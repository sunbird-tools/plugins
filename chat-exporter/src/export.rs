//! One export, from the first request to the finished file.

use std::collections::{
   HashMap,
   HashSet,
   VecDeque,
};

use serde::Deserialize as _;
use serde_json::Value;
use transcript::{
   book::{
      Book,
      Place,
   },
   html::{
      Html,
      Look,
      Media,
      Post,
      invite_codes,
   },
   model::{
      Channel,
      Message,
      snowflake_at,
      snowflake_ms,
   },
   plain::{
      Csv,
      Json,
      Text,
   },
   time::{
      Clock,
      iso,
   },
};

use crate::{
   cache::{
      self,
      Known,
      Raw,
   },
   choice::{
      Format,
      Keep,
      Picked,
      Settings,
   },
   discord::{
      self,
      Fail,
   },
   files::{
      File,
      Saved,
   },
   media::{
      Shelf,
      font_file,
      fonts,
   },
   sunbird::plugin::host::{
      local_offset,
      now as unix_now,
   },
   words,
};

const PAGE: usize = 100;

pub fn now() -> i64 {
   unix_now().cast_signed()
}

/// Minutes east of UTC at a moment, with daylight saving time.
pub fn offset(at: i64) -> i32 {
   local_offset(u64::try_from(at).unwrap_or(0)).unwrap_or(0) / 60
}

pub fn clock() -> Clock {
   let lang = words::lang();
   let british = words::british();
   let hours24 = Settings::load()
      .hours24
      .unwrap_or(british || lang == transcript::lang::Lang::De);
   Clock {
      offset,
      lang,
      hours24,
      british,
   }
}

/// Which messages to take.
#[derive(Clone, Copy, Debug, Default)]
pub struct Range {
   /// Messages with a higher id than this.
   pub after:  u64,
   /// Messages with a lower id than this.
   pub until:  Option<u64>,
   /// Only this many, counted from the newest.
   pub newest: Option<usize>,
}

impl Range {
   /// Everything sent between two moments, the second one left out.
   pub fn between(from: i64, to: Option<i64>) -> Self {
      let id = |at| snowflake_at(at).parse::<u64>().unwrap_or(0);
      Self {
         after:  id(from).saturating_sub(1),
         until:  to.map(id),
         newest: None,
      }
   }

   const fn is_everything(&self) -> bool {
      self.after == 0 && self.until.is_none() && self.newest.is_none()
   }

   fn has(&self, id: u64) -> bool {
      id > self.after && self.until.is_none_or(|until| id < until)
   }
}

/// How far an export is.
#[derive(Clone, Copy, Debug, Default)]
pub struct Progress {
   /// From 0 to 1.
   pub part:     f32,
   pub messages: u64,
   pub files:    u64,
   /// When the last message was sent.
   pub at:       Option<i64>,
}

/// A finished export.
#[derive(Clone, Debug)]
pub struct Report {
   pub saved:    Saved,
   pub messages: u64,
   pub files:    u64,
   pub threads:  u64,
   pub missed:   u64,
}

/// An export that ended early.
#[derive(Clone, Debug)]
pub struct Broken {
   pub fail: Fail,
   /// What it wrote until then. Plugins can't delete files.
   pub left: Option<Saved>,
}

impl From<Fail> for Broken {
   fn from(fail: Fail) -> Self {
      Self { fail, left: None }
   }
}

fn id_of(value: &Value) -> u64 {
   value["id"]
      .as_str()
      .and_then(|id| id.parse().ok())
      .unwrap_or(0)
}

/// Reads a channel in pages, oldest message first.
struct Pages {
   channel: String,
   range:   Range,
   /// The newest messages, when only those are wanted. They are read before
   /// anything is written, since Discord hands them out backwards.
   held:    Option<VecDeque<Value>>,
   done:    bool,
}

impl Pages {
   fn new(channel: &str, range: Range) -> Self {
      Self {
         channel: channel.to_owned(),
         range,
         held: None,
         done: false,
      }
   }

   async fn hold(&mut self, count: usize, tick: &dyn Fn() -> Result<(), Fail>) -> Result<(), Fail> {
      let mut held = VecDeque::new();
      let mut before = self.range.until;
      while held.len() < count {
         tick()?;
         let limit = (count - held.len()).min(PAGE);
         let edge = before.map_or_else(String::new, |id| format!("&before={id}"));
         let page = self.get(&format!("limit={limit}{edge}")).await?;
         let full = page.len() == limit;
         // Pages arrive newest first.
         for message in page {
            before = Some(id_of(&message));
            held.push_front(message);
         }
         if !full {
            break;
         }
      }
      self.held = Some(held);
      Ok(())
   }

   async fn get(&self, query: &str) -> Result<Vec<Value>, Fail> {
      let body = discord::value(&format!("/channels/{}/messages?{query}", self.channel)).await?;
      let Value::Array(mut page) = body else {
         return Err(Fail::Offline);
      };
      page.sort_by_key(|message| std::cmp::Reverse(id_of(message)));
      Ok(page)
   }

   /// The next messages, or none at the end.
   async fn next(&mut self, tick: &dyn Fn() -> Result<(), Fail>) -> Result<Vec<Value>, Fail> {
      tick()?;
      if let (Some(count), None) = (self.range.newest, &self.held) {
         self.hold(count, tick).await?;
      }
      if let Some(held) = &mut self.held {
         return Ok(held.drain(..held.len().min(PAGE)).collect());
      }
      if self.done {
         return Ok(Vec::new());
      }
      let mut page = self
         .get(&format!("limit={PAGE}&after={}", self.range.after))
         .await?;
      page.reverse();
      self.done = page.len() < PAGE;
      if let Some(last) = page.last() {
         self.range.after = id_of(last);
      }
      if let Some(until) = self.range.until {
         let before = page.len();
         page.retain(|message| id_of(message) < until);
         self.done |= page.len() < before;
      }
      Ok(page)
   }
}

/// A thread, with what Discord's thread list says about it.
struct Found {
   raw:     Value,
   thread:  Channel,
   first:   Option<Message>,
   last_id: u64,
}

impl Found {
   fn new(raw: Value) -> Option<Self> {
      let thread = Channel::deserialize(&raw)
         .ok()
         .filter(|thread| !thread.id.is_empty())?;
      let last_id = raw["last_message_id"]
         .as_str()
         .and_then(|id| id.parse().ok())
         .unwrap_or(0);
      Some(Self {
         raw,
         thread,
         first: None,
         last_id,
      })
   }

   fn id(&self) -> u64 {
      self.thread.id.parse().unwrap_or(0)
   }

   fn is_in(&self, range: Range) -> bool {
      range.has(self.id()) || range.has(self.last_id)
   }
}

/// Every thread of a channel that the user can see, the newest first.
async fn threads(
   channel: &str,
   last: &mut HashMap<String, Message>,
   tick: &dyn Fn() -> Result<(), Fail>,
) -> Result<Vec<Found>, Fail> {
   const LIMIT: usize = 25;
   let mut found: Vec<Found> = Vec::new();
   for archived in [false, true] {
      let mut offset = 0;
      loop {
         tick()?;
         let path = format!(
            "/channels/{channel}/threads/search?archived={archived}&sort_by=creation_time&\
             sort_order=desc&limit={LIMIT}&offset={offset}"
         );
         let page = match discord::value(&path).await {
            Ok(page) => page,
            // Not every channel has a list, and messages name their threads
            // too.
            Err(Fail::Status(_)) => break,
            Err(fail) => return Err(fail),
         };
         let list = |name: &str| page[name].as_array().cloned().unwrap_or_default();
         let raw = list("threads");
         offset += raw.len();
         let mut firsts: HashMap<String, Message> = list("first_messages")
            .iter()
            .filter_map(|message| Message::deserialize(message).ok())
            .map(|message| (message.channel_id.clone(), message))
            .collect();
         for message in list("most_recent_messages") {
            if let Ok(message) = Message::deserialize(&message) {
               last.insert(message.channel_id.clone(), message);
            }
         }
         let empty = raw.is_empty();
         for mut one in raw.into_iter().filter_map(Found::new) {
            one.first = firsts.remove(&one.thread.id);
            if !found.iter().any(|other| other.thread.id == one.thread.id) {
               found.push(one);
            }
         }
         if empty || page["has_more"].as_bool() != Some(true) {
            break;
         }
      }
   }
   found.sort_by_key(|one| std::cmp::Reverse(one.id()));
   Ok(found)
}

/// Finds a place's threads, and fails when there is nothing to export. This has
/// to be known before the first file is made, since it can't be taken back.
async fn survey(
   channel: &Channel,
   range: Range,
   with_threads: bool,
   last: &mut HashMap<String, Message>,
   tick: &dyn Fn() -> Result<(), Fail>,
) -> Result<Vec<Found>, Fail> {
   let place = channel.place();
   let forum = place == Place::Forum;
   let holds_threads = matches!(place, Place::Text | Place::News | Place::Forum);
   let mut found = Vec::new();
   if (with_threads || forum) && holds_threads {
      found = threads(&channel.id, last, tick).await?;
   }
   let empty = if forum {
      found.retain(|one| one.is_in(range));
      // For a forum, "the newest 100" means posts.
      found.truncate(range.newest.unwrap_or(usize::MAX));
      found.is_empty()
   } else {
      tick()?;
      let path = format!(
         "/channels/{}/messages?limit=1&after={}",
         channel.id, range.after
      );
      let first = discord::value(&path).await?;
      let written = first
         .get(0)
         .is_some_and(|message| range.has(id_of(message)));
      !written && (range.newest.is_some() || !found.iter().any(|one| one.is_in(range)))
   };
   if empty { Err(Fail::Empty) } else { Ok(found) }
}

enum Writer {
   Html(Box<Html>),
   Text(Text),
   Json(Json),
   Csv(Csv),
}

/// An export under way.
struct Run<'a> {
   file:       File,
   writer:     Writer,
   book:       Book,
   raw:        Raw,
   known:      Known,
   shelf:      Shelf,
   progress:   Progress,
   /// Invites already asked about.
   invites:    HashSet<String>,
   /// Fonts of names, waiting to be written behind the messages that use them.
   name_fonts: String,
   watch:      &'a dyn Fn(Progress) -> Result<(), Fail>,
}

/// Exports a channel. `watch` hears about every step and can end it.
pub async fn run(
   channel: u64,
   picked: &Picked,
   range: Range,
   watch: &dyn Fn(Progress) -> Result<(), Fail>,
) -> Result<Report, Broken> {
   let settings = Settings::load();
   watch(Progress::default())?;
   let (book, raw) = cache::book(channel).await?;
   let clock = clock();
   let now = now();
   let day = iso(now + i64::from(offset(now)) * 60_000);
   let server = book
      .guild
      .as_ref()
      .map(|guild| format!("{} - ", guild.name))
      .unwrap_or_default();
   let stem = format!("{server}{} - {}", book.title(), &day[..10]);
   let mut shelf = Shelf::new(
      if picked.format == Format::Html {
         picked.keep
      } else {
         Keep::Online
      },
      settings.largest,
   );
   let tick = || watch(Progress::default());
   let found = survey(
      &book.channel,
      range,
      picked.threads,
      &mut shelf.last_messages,
      &tick,
   )
   .await?;
   let extension = picked.format.id();
   let file = if shelf.fills_folder() {
      File::in_folder(&stem, extension)?
   } else {
      File::ask(&stem, extension).await?
   };
   let saved = file.saved();
   let writer = match picked.format {
      Format::Html => {
         let look = Look {
            theme: picked.theme(),
            clock,
            now,
            fonts: fonts().await,
            nonce: nonce(channel),
         };
         Writer::Html(Box::new(Html::new(look)))
      },
      Format::Text => Writer::Text(Text { clock, now }),
      Format::Json => Writer::Json(Json::default()),
      Format::Csv => Writer::Csv(Csv { clock, now }),
   };
   let mut run = Run {
      file,
      writer,
      book,
      raw,
      known: Known::default(),
      shelf,
      progress: Progress::default(),
      invites: HashSet::new(),
      name_fonts: String::new(),
      watch,
   };
   match run.all(range, picked.threads, found).await {
      Ok(threads) => {
         Ok(Report {
            saved,
            messages: run.progress.messages,
            files: run.shelf.saved,
            threads,
            missed: run.shelf.missed,
         })
      },
      Err(fail) => {
         Err(Broken {
            fail,
            left: Some(saved),
         })
      },
   }
}

/// A word no message could know in advance. It lets only the page's own script
/// run.
fn nonce(channel: u64) -> String {
   let mut state = unix_now() ^ channel.rotate_left(32);
   let mut out = String::new();
   for _ in 0..2 {
      // SplitMix64
      state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
      let mut mixed = state;
      mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
      mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
      out += &format!("{:016x}", mixed ^ (mixed >> 31));
   }
   out
}

impl Run<'_> {
   fn tick(&self) -> Result<(), Fail> {
      (self.watch)(Progress {
         files: self.shelf.saved,
         ..self.progress
      })
   }

   async fn all(
      &mut self,
      range: Range,
      with_threads: bool,
      mut found: Vec<Found>,
   ) -> Result<u64, Fail> {
      let channel = self.book.channel.clone();
      let forum = channel.place() == Place::Forum;
      self.open(&self.note(range)).await?;
      let mut range = range;
      if forum {
         range.newest = None;
         self.posts(&found).await?;
      } else {
         let share = if found.is_empty() { 1.0 } else { 0.7 };
         let mut oldest = None;
         self
            .channel(&channel, range, (0.0, share), &mut |messages| {
               oldest = oldest.or_else(|| messages.first().map(id_of));
               for message in messages {
                  // Threads that Discord's list left out.
                  if with_threads
                     && let Some(one) = Found::new(message["thread"].clone())
                     && !found.iter().any(|other| other.thread.id == one.thread.id)
                  {
                     found.push(one);
                  }
               }
            })
            .await?;
         if range.newest.take().is_some() {
            range.after = oldest.map_or(u64::MAX, |id| id.saturating_sub(1));
         }
         found.retain(|one| one.is_in(range));
      }
      self.end_channel().await?;
      if !with_threads && !forum {
         found.clear();
      }
      let base = if forum { 0.0 } else { 0.7 };
      let total = found.len();
      let mut written = 0;
      for (at, one) in found.iter().enumerate() {
         #[expect(clippy::cast_precision_loss, reason = "only moves a bar")]
         let edge = |at: usize| base + (1.0 - base) * at as f32 / total as f32;
         // A post opened before the range still shows how it began.
         let mut inner = range;
         if forum && range.has(one.id()) {
            inner.after = 0;
         }
         written += u64::from(self.thread(one, inner, (edge(at), edge(at + 1))).await?);
      }
      self.close().await?;
      Ok(written)
   }

   /// Says at the top of the page that it doesn't hold the whole chat.
   fn note(&self, range: Range) -> String {
      if range.is_everything() || range.newest.is_some() {
         return String::new();
      }
      let clock = clock();
      let date = |id: u64| clock.long_date(snowflake_ms(&id.to_string()));
      let start = if range.after == 0 {
         self.book.channel.id.parse().unwrap_or(0)
      } else {
         range.after + 1
      };
      let end = range.until.map_or_else(
         || clock.long_date(now()),
         |until| date(until.saturating_sub(1 << 22)),
      );
      words::part(clock.lang, &date(start), &end)
   }

   /// Writes every message of one channel or thread.
   async fn channel(
      &mut self,
      channel: &Channel,
      range: Range,
      (low, high): (f32, f32),
      each: &mut dyn FnMut(&[Value]),
   ) -> Result<(), Fail> {
      let mut pages = Pages::new(&channel.id, range);
      let end = range
         .until
         .map_or_else(now, |until| snowflake_ms(&until.to_string()).min(now()));
      let mut start = None;
      loop {
         let progress = self.progress;
         let watch = self.watch;
         let values = pages.next(&|| watch(progress)).await?;
         let Some(last) = values.last() else {
            return Ok(());
         };
         let at = snowflake_ms(&id_of(last).to_string());
         let start = *start.get_or_insert_with(|| snowflake_ms(&id_of(&values[0]).to_string()));
         each(&values);
         self.page(channel, &values).await?;
         self.progress.messages += values.len() as u64;
         self.progress.at = Some(at);
         #[expect(clippy::cast_precision_loss, reason = "only moves a bar")]
         let part = ((at - start) as f32 / (end - start).max(1) as f32).clamp(0.0, 1.0);
         self.progress.part = low + (high - low) * part;
         self.tick()?;
      }
   }

   async fn page(&mut self, channel: &Channel, values: &[Value]) -> Result<(), Fail> {
      if let Writer::Json(json) = &mut self.writer {
         let text = json.page(values);
         return self.file.write(&text).await;
      }
      let messages: Vec<_> = values
         .iter()
         .filter_map(|value| Message::deserialize(value).ok())
         .collect();
      self.known.learn(&messages, &mut self.book).await;
      let text = match &self.writer {
         Writer::Html(_) => return self.html_page(&messages).await,
         Writer::Text(text) => text.messages(&messages, &self.book),
         Writer::Csv(csv) => csv.messages(&messages, channel, &self.book),
         Writer::Json(_) => String::new(),
      };
      self.file.write(&text).await
   }

   /// Writes a piece of the page twice: once to learn which files it needs, and
   /// again once they are fetched.
   async fn draw(
      &mut self,
      sizes: &HashMap<String, u64>,
      write: &dyn Fn(&mut Html, &Book, &dyn Media) -> String,
   ) -> Result<String, Fail> {
      let Writer::Html(html) = &mut self.writer else {
         return Ok(String::new());
      };
      let dry = self.shelf.dry();
      let mut probe = html.as_ref().clone();
      let _ = write(&mut probe, &self.book, &dry);
      let wants = dry.take();
      for font in probe.missing_fonts() {
         let style = html.name_font(font, font_file(&font.url()).await.as_deref());
         self.name_fonts += &style;
      }
      let (watch, progress) = (self.watch, self.progress);
      self
         .shelf
         .stock(wants, sizes, &mut self.file, &|| watch(progress))
         .await?;
      Ok(write(html, &self.book, &self.shelf) + &std::mem::take(&mut self.name_fonts))
   }

   async fn html_page(&mut self, messages: &[Message]) -> Result<(), Fail> {
      self.shelf.read_texts(messages).await;
      self.learn_invites(messages).await?;
      self.learn_threads(messages).await?;
      let files = messages.iter().flat_map(|message| {
         let inner = message
            .message_snapshots
            .iter()
            .flat_map(|one| &one.message.attachments);
         message.attachments.iter().chain(inner)
      });
      let sizes = files.flat_map(|file| {
         [
            (file.url.clone(), file.size),
            (file.proxy_url.clone(), file.size),
         ]
      });
      let text = self
         .draw(&sizes.collect(), &|html, book, media| {
            html.page(messages, book, media)
         })
         .await?;
      self.file.write(&text).await
   }

   async fn learn_invites(&mut self, messages: &[Message]) -> Result<(), Fail> {
      let codes: Vec<_> = messages
         .iter()
         .flat_map(|message| invite_codes(&message.content))
         .filter(|code| self.invites.insert((*code).to_owned()))
         .collect();
      for code in codes {
         self.tick()?;
         // An invite that ran out simply stays a link.
         if let Ok(invite) = discord::value(&format!("/invites/{code}?with_counts=true")).await
            && let Ok(invite) = serde_json::from_value(invite)
         {
            self.book.invites.insert(code.to_owned(), invite);
         }
      }
      Ok(())
   }

   /// Finds the last message of each thread that a message shows a card for.
   async fn learn_threads(&mut self, messages: &[Message]) -> Result<(), Fail> {
      let ids = messages
         .iter()
         .filter_map(|message| message.thread.as_ref().map(|thread| &thread.id));
      for id in ids {
         if self.shelf.last_messages.contains_key(id) {
            continue;
         }
         self.tick()?;
         let Ok(page) = discord::value(&format!("/channels/{id}/messages?limit=1")).await else {
            continue;
         };
         if let Ok(last) = Message::deserialize(&page[0]) {
            self.shelf.last_messages.insert(id.clone(), last);
         }
      }
      let last: Vec<_> = messages
         .iter()
         .filter_map(|message| {
            self
               .shelf
               .last_messages
               .get(&message.thread.as_ref()?.id)
               .cloned()
         })
         .collect();
      self.known.learn(&last, &mut self.book).await;
      Ok(())
   }

   async fn open(&mut self, note: &str) -> Result<(), Fail> {
      if matches!(self.writer, Writer::Html(_)) {
         let text = self
            .draw(&HashMap::new(), &|html, book, media| {
               html.open(book, media, note)
            })
            .await?;
         self.file.write(&text).await?;
         return self.shelf.begin(&self.file).await;
      }
      let text = match &mut self.writer {
         Writer::Text(text) => text.head(&self.book.channel, &self.book),
         Writer::Json(json) => json.open(&self.raw.guild, &self.raw.channel, now()),
         Writer::Csv(_) => Csv::head().to_owned(),
         Writer::Html(_) => return Ok(()),
      };
      self.file.write(&text).await
   }

   /// A forum has no messages of its own, only a list of posts.
   async fn posts(&mut self, found: &[Found]) -> Result<(), Fail> {
      if !matches!(self.writer, Writer::Html(_)) {
         return Ok(());
      }
      let firsts: Vec<_> = found.iter().filter_map(|one| one.first.clone()).collect();
      self.known.learn(&firsts, &mut self.book).await;
      for batch in found.chunks(50) {
         self.tick()?;
         let posts: Vec<_> = batch
            .iter()
            .map(|one| {
               Post {
                  thread: one.thread.clone(),
                  first:  one.first.clone(),
               }
            })
            .collect();
         let text = self
            .draw(&HashMap::new(), &|html, book, media| {
               html.posts(&posts, book, media)
            })
            .await?;
         self.file.write(&text).await?;
      }
      Ok(())
   }

   async fn end_channel(&mut self) -> Result<(), Fail> {
      let text = match &mut self.writer {
         Writer::Html(html) => html.end_channel(),
         Writer::Json(json) => json.end_channel().to_owned(),
         Writer::Text(_) | Writer::Csv(_) => return Ok(()),
      };
      self.file.write(&text).await
   }

   /// Writes one thread. False when the user may not read it.
   async fn thread(&mut self, one: &Found, range: Range, span: (f32, f32)) -> Result<bool, Fail> {
      self.tick()?;
      // Asks before anything is written, so a closed thread leaves no empty
      // panel.
      match discord::value(&format!("/channels/{}/messages?limit=1", one.thread.id)).await {
         Ok(_) => {},
         Err(Fail::Status(_)) => return Ok(false),
         Err(fail) => return Err(fail),
      }
      self
         .book
         .channels
         .insert(one.thread.id.clone(), one.thread.clone());
      let text = match &mut self.writer {
         Writer::Html(_) => {
            let thread = one.thread.clone();
            self
               .draw(&HashMap::new(), &|html, book, media| {
                  html.open_thread(&thread, book, media)
               })
               .await?
         },
         Writer::Text(text) => format!("\n{}", text.head(&one.thread, &self.book)),
         Writer::Json(json) => json.open_thread(&one.raw),
         Writer::Csv(_) => String::new(),
      };
      self.file.write(&text).await?;
      self.channel(&one.thread, range, span, &mut |_| {}).await?;
      let text = match &mut self.writer {
         Writer::Html(html) => html.close_thread(),
         Writer::Json(json) => json.close_thread().to_owned(),
         Writer::Text(_) | Writer::Csv(_) => return Ok(true),
      };
      self.file.write(&text).await?;
      Ok(true)
   }

   async fn close(&self) -> Result<(), Fail> {
      let text = match &self.writer {
         Writer::Html(html) => html.close(),
         Writer::Json(json) => json.close().to_owned(),
         Writer::Text(_) | Writer::Csv(_) => return Ok(()),
      };
      self.file.write(&text).await
   }
}
