//! A transcript as one HTML page that looks like Discord.
//!
//! The page is written in pieces, so a channel of any length needs no more
//! memory than one page of its messages: [`Html::open`], then [`Html::page`]
//! for each batch, then [`Html::close`].

mod card;
mod component;
mod embed;
mod forum;
mod markup;
mod media;
mod message;
mod system;
#[cfg(test)] mod tests;

use std::{
   cell::RefCell,
   collections::{
      BTreeMap,
      BTreeSet,
   },
   fmt::{
      self,
      Display,
      Write as _,
   },
};

pub use card::invite_codes;
pub use forum::Post;
pub use media::previews_text;
use serde::Serialize;
pub use system::system_text;

use crate::{
   book::{
      Book,
      Place,
   },
   facts::{
      facts,
      handle,
   },
   model::{
      Channel,
      Message,
      User,
      flag,
      snowflake_ms,
   },
   plain::path,
   time::{
      Clock,
      parse_iso,
   },
};

const THEME: &str = include_str!("../assets/theme.css");
const STYLE: &str = include_str!("../assets/chat.css");
const SCRIPT: &str = include_str!("../assets/chat.js");
const ICONS: &str = include_str!("../assets/icons.svg");
/// Shown in the tab where there is no server picture: a channel mark on
/// Discord's blurple.
const TAB_ICON: &str = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 \
                        32 32'%3E%3Crect width='32' height='32' rx='9' \
                        fill='%235865f2'/%3E%3Cpath d='M13.5 8 11 24M21 8l-2.5 16M8.5 13h16M7.5 \
                        19h16' fill='none' stroke='%23fff' stroke-width='2.6' \
                        stroke-linecap='round'/%3E%3C/svg%3E";
const HIGHLIGHT: &str = include_str!("../assets/highlight.min.js");

/// Discord's themes, named as its settings name them.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Theme {
   Light,
   Ash,
   #[default]
   Dark,
   Onyx,
}

impl Theme {
   #[must_use]
   pub const fn id(self) -> &'static str {
      match self {
         Self::Light => "light",
         Self::Ash => "ash",
         Self::Dark => "dark",
         Self::Onyx => "onyx",
      }
   }
}

/// What a file is for, which decides whether it is worth saving.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Kind {
   Avatar,
   Emoji,
   Image,
   Video,
   Audio,
   File,
}

/// Where the page finds a file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Src {
   /// On the web.
   Link(String),
   /// Beside the page, as a relative path.
   Stored(String),
   /// Inside the page, as the number of its data block.
   Inside(usize),
}

/// Answers where each file went.
pub trait Media {
   fn find(&self, url: &str, kind: Kind, name: &str) -> Src;

   /// The content of a small text file, when it was fetched.
   fn text(&self, _url: &str) -> Option<&str> {
      None
   }

   /// The newest message of a thread, for its card.
   fn last_message(&self, _thread: &str) -> Option<&Message> {
      None
   }
}

/// Leaves every file on the web.
pub struct Online;

impl Media for Online {
   fn find(&self, url: &str, _: Kind, _: &str) -> Src {
      Src::Link(url.to_owned())
   }
}

/// A file the page refers to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Want {
   pub url:  String,
   pub kind: Kind,
   pub name: String,
}

/// Collects the files a piece of the page needs, for a dry run before they are
/// fetched.
#[derive(Default)]
pub struct Wanted(RefCell<Vec<Want>>);

impl Wanted {
   #[must_use]
   pub fn take(self) -> Vec<Want> {
      self.0.into_inner()
   }
}

impl Media for Wanted {
   fn find(&self, url: &str, kind: Kind, name: &str) -> Src {
      let mut wants = self.0.borrow_mut();
      if !wants.iter().any(|want| want.url == url) {
         wants.push(Want {
            url: url.to_owned(),
            kind,
            name: name.to_owned(),
         });
      }
      Src::Link(url.to_owned())
   }
}

/// One cut of a typeface, as base64 WOFF2.
#[derive(Clone, Debug)]
pub struct Font {
   pub family: &'static str,
   pub weight: u16,
   pub italic: bool,
   pub data:   String,
}

/// A font someone can pick for their name: its number, its family, its weight
/// and its file.
pub struct NameFont {
   pub id: u32,
   family: &'static str,
   weight: u16,
   file:   &'static str,
}

impl NameFont {
   /// Where Discord keeps the font.
   #[must_use]
   pub fn url(&self) -> String {
      format!("https://discord.com/assets/{}.woff2", self.file)
   }
}

const NAME_FONTS: [NameFont; 12] = {
   const fn font(id: u32, family: &'static str, weight: u16, file: &'static str) -> NameFont {
      NameFont {
         id,
         family,
         weight,
         file,
      }
   }
   [
      font(3, "Sakura", 400, "33d4f12a85e1f736"),
      font(4, "Jellybean", 400, "e6f5f44abb520735"),
      font(6, "Modern", 500, "c560709c3470bb66"),
      font(7, "Medieval", 400, "52b541f86401a5b6"),
      font(8, "8Bit", 400, "69c735ca5c604de7"),
      font(10, "Vampyre", 400, "8f20cb550d739cea"),
      font(12, "Tempo", 600, "27b34a77ba5d693e"),
      font(13, "Monkey Bars", 700, "45ef50dce38a931a"),
      font(14, "Mainframe", 700, "4841dace333e9054"),
      font(15, "Headbang", 400, "c00df4f25667809b"),
      font(16, "Journal", 700, "aa59ae54ce7e540a"),
      font(17, "Pricedown", 700, "a7bafac436428e6c"),
   ]
};

fn name_font(id: u32) -> Option<&'static NameFont> {
   NAME_FONTS.iter().find(|font| font.id == id)
}

/// How the whole page looks.
#[derive(Clone, Debug)]
pub struct Look {
   pub theme: Theme,
   pub clock: Clock,
   /// When the export runs, in milliseconds since 1970. Relative times count
   /// from here.
   pub now:   i64,
   pub fonts: Vec<Font>,
   /// Lets this page's own script run and nothing else.
   pub nonce: String,
}

/// The message above the next one, as far as grouping cares.
#[derive(Clone, Debug)]
struct Above {
   author:      String,
   username:    String,
   application: Option<String>,
   chat:        bool,
   flags:       u64,
   at:          i64,
   opens_post:  bool,
}

/// What the card of a person says.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Person {
   id:     String,
   name:   String,
   #[serde(skip_serializing_if = "Option::is_none")]
   handle: Option<String>,
   #[serde(skip_serializing_if = "std::ops::Not::not")]
   app:    bool,
   #[serde(skip_serializing_if = "std::ops::Not::not")]
   hook:   bool,
}

/// Writes the page. It remembers the last message, so groups and day lines
/// carry across pages.
#[derive(Clone)]
pub struct Html {
   look:      Look,
   above:     Option<Above>,
   highlight: bool,
   /// Whoever opened the thread being written.
   starter:   Option<String>,
   in_thread: bool,
   /// The name fonts used so far, and those the page already got.
   fonts:     RefCell<BTreeSet<u32>>,
   given:     BTreeSet<u32>,
   /// Everyone drawn so far, for the cards that open on a name.
   people:    RefCell<BTreeMap<String, Person>>,
}

/// Text made safe for HTML content and quoted attributes.
pub(crate) struct Esc<'a>(pub &'a str);

impl Display for Esc<'_> {
   fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      let mut from = 0;
      for (at, byte) in self.0.bytes().enumerate() {
         let safe = match byte {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            b'"' => "&quot;",
            b'\'' => "&#39;",
            _ => continue,
         };
         f.write_str(&self.0[from..at])?;
         f.write_str(safe)?;
         from = at + 1;
      }
      f.write_str(&self.0[from..])
   }
}

/// Appends formatted text. Writing to a string can't fail.
macro_rules! put {
   ($out:expr, $($arg:tt)*) => {{ let _ = write!($out, $($arg)*); }};
}
pub(crate) use put;

/// An icon from the page's sprite.
pub(crate) struct Icon(pub &'static str);

impl Display for Icon {
   fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
      write!(
         f,
         r##"<svg class="i" aria-hidden="true"><use href="#i-{}"/></svg>"##,
         self.0
      )
   }
}

/// One batch of messages being written.
pub(crate) struct Page<'a> {
   pub book:      &'a Book,
   pub look:      &'a Look,
   pub media:     &'a dyn Media,
   pub starter:   Option<&'a str>,
   pub highlight: bool,
   pub fonts:     &'a RefCell<BTreeSet<u32>>,
   pub people:    &'a RefCell<BTreeMap<String, Person>>,
   pub out:       String,
}

pub(crate) const fn place_icon(place: Place) -> &'static str {
   match place {
      Place::Text => "text",
      Place::Voice => "voice",
      Place::Stage => "stage",
      Place::News => "news",
      Place::Forum => "forum",
      Place::Thread => "thread",
      Place::Direct => "at",
      Place::Group => "group",
   }
}

/// The icon over a chat itself. A voice channel's chat has its own, apart from
/// the channel's.
const fn chat_icon(place: Place) -> &'static str {
   match place {
      Place::Voice | Place::Stage => "chat",
      _ => place_icon(place),
   }
}

impl Page<'_> {
   /// The attribute that points an element at a file.
   pub fn src(&self, url: &str, kind: Kind, name: &str) -> String {
      match self.media.find(url, kind, name) {
         Src::Link(url) if !web_url(&url) => String::new(),
         Src::Link(path) | Src::Stored(path) => format!(r#" src="{}""#, Esc(&path)),
         Src::Inside(id) => format!(r#" data-m="{id}""#),
      }
   }

   /// The attribute that says whose name or picture an element is.
   pub fn whose(&self, user: &User) -> String {
      if user.id.is_empty() {
         return String::new();
      }
      let hook = user.is_webhook();
      // One webhook posts under many names.
      let key = if hook {
         format!("{}:{}", user.id, user.username)
      } else {
         user.id.clone()
      };
      let attribute = format!(r#" data-u="{}""#, Esc(&key));
      self.people.borrow_mut().entry(key).or_insert_with(|| {
         Person {
            id: user.id.clone(),
            name: self.book.name(user).to_owned(),
            handle: handle(user),
            app: user.bot,
            hook,
         }
      });
      attribute
   }

   /// The attribute that links to a file.
   pub fn href(&self, url: &str, kind: Kind, name: &str) -> String {
      match self.media.find(url, kind, name) {
         Src::Link(url) if !web_url(&url) => String::new(),
         Src::Link(path) | Src::Stored(path) => {
            format!(r#" href="{}" target="_blank" rel="noreferrer""#, Esc(&path))
         },
         Src::Inside(id) => {
            format!(r##" href="#" data-save="{id}" download="{}""##, Esc(name))
         },
      }
   }
}

/// Only web addresses are loaded, whatever a message claims.
fn web_url(url: &str) -> bool {
   url.starts_with("https://") || url.starts_with("http://")
}

impl Html {
   #[must_use]
   pub const fn new(look: Look) -> Self {
      Self {
         look,
         above: None,
         highlight: false,
         starter: None,
         in_thread: false,
         fonts: RefCell::new(BTreeSet::new()),
         given: BTreeSet::new(),
         people: RefCell::new(BTreeMap::new()),
      }
   }

   fn batch<'a>(&'a self, book: &'a Book, media: &'a dyn Media) -> Page<'a> {
      Page {
         book,
         look: &self.look,
         media,
         starter: self.starter.as_deref(),
         highlight: false,
         fonts: &self.fonts,
         people: &self.people,
         out: String::new(),
      }
   }

   /// Fonts of names written so far that the page doesn't hold yet.
   pub fn missing_fonts(&self) -> Vec<&'static NameFont> {
      self
         .fonts
         .borrow()
         .difference(&self.given)
         .filter_map(|id| name_font(*id))
         .collect()
   }

   /// Puts a name's font into the page. Without its data the name keeps the
   /// normal font.
   #[must_use]
   pub fn name_font(&mut self, font: &NameFont, base64: Option<&str>) -> String {
      self.given.insert(font.id);
      base64.map_or_else(String::new, |data| {
         format!(
            "<style>{}</style>\n",
            face(font.family, font.weight, "normal", data)
         )
      })
   }

   /// Everything before the first message.
   #[must_use]
   pub fn open(&mut self, book: &Book, media: &dyn Media, note: &str) -> String {
      let parent = book
         .channel
         .parent_id
         .as_ref()
         .and_then(|id| book.channels.get(id));
      let post = parent.is_some_and(|parent| parent.place() == Place::Forum);
      self.starter = book.channel.owner_id.clone().filter(|_| post);
      self.in_thread = post;
      let mut page = self.batch(book, media);
      let lang = self.look.clock.lang;
      let heading = tab_title(book);
      let about = lang
         .page_about()
         .replace("{date}", &self.look.clock.long_date(self.look.now))
         .replace("{chat}", &path(&book.channel, book));
      let icon = page.tab_icon();
      put!(
         page.out,
         "<!DOCTYPE html>\n<html lang=\"{}\" data-theme=\"{}\">\n<head>\n<meta \
          charset=\"utf-8\">\n<meta http-equiv=\"Content-Security-Policy\" content=\"default-src \
          'none'; img-src 'self' https: data: blob: file:; media-src 'self' https: data: blob: \
          file:; style-src 'unsafe-inline'; font-src data:; script-src 'nonce-{}'; connect-src \
          'none'; base-uri 'none'; form-action 'none'\">\n<meta name=\"viewport\" \
          content=\"width=device-width, initial-scale=1\">\n<meta name=\"referrer\" \
          content=\"no-referrer\">\n<title>{}</title>\n<meta name=\"description\" \
          content=\"{}\">\n<meta name=\"generator\" content=\"Chat Exporter for \
          Sunbird\">\n{icon}\n<style>\n",
         lang.code(),
         self.look.theme.id(),
         Esc(&self.look.nonce),
         Esc(&heading),
         Esc(&about),
      );
      for font in &self.look.fonts {
         let style = if font.italic { "italic" } else { "normal" };
         page.out += &face(font.family, font.weight, style, &font.data);
      }
      put!(
         page.out,
         "{THEME}{STYLE}</style>\n</head>\n<body>\n{ICONS}\n<div class=\"app\">\n"
      );
      page.pane_open(&book.channel, None);
      page.start(&book.channel, note);
      page.out
   }

   /// One batch of messages, oldest first.
   #[must_use]
   pub fn page(&mut self, messages: &[Message], book: &Book, media: &dyn Media) -> String {
      if messages.is_empty() {
         return String::new();
      }
      let mut above = self.above.take();
      let mut page = self.batch(book, media);
      // The browser skips drawing batches that are off screen, and needs a
      // first guess at how tall they are.
      put!(
         page.out,
         "<div class=\"part\" style=\"contain-intrinsic-size:auto {}px\">\n",
         messages.len() * 56
      );
      for message in messages {
         let at = moment(message);
         let clock = &self.look.clock;
         if above
            .as_ref()
            .is_none_or(|above| clock.day_number(above.at) != clock.day_number(at))
         {
            let day = clock.long_date(at);
            put!(
               page.out,
               "<div class=\"day\" role=\"separator\"><span>{}</span></div>\n",
               Esc(&day)
            );
         }
         let first = above
            .as_ref()
            .is_none_or(|above| starts_group(above, message, at, clock));
         page.message(message, at, first);
         above = Some(Above {
            author: message.author.id.clone(),
            username: message.author.username.clone(),
            application: message.application_id.clone(),
            chat: message.is_chat(),
            flags: message.flags,
            at,
            opens_post: self.in_thread && message.id == message.channel_id,
         });
      }
      page.out.push_str("</div>\n");
      let Page { highlight, out, .. } = page;
      self.highlight |= highlight;
      self.above = above;
      out
   }

   /// Ends the channel. Threads follow, then [`Self::close`].
   #[must_use]
   pub fn end_channel(&mut self) -> String {
      self.above = None;
      "</div></div></main>\n".to_owned()
   }

   /// Opens a panel for one thread, filled by further calls to [`Self::page`].
   #[must_use]
   pub fn open_thread(&mut self, thread: &Channel, book: &Book, media: &dyn Media) -> String {
      self.above = None;
      self.in_thread = true;
      self.starter = thread
         .owner_id
         .clone()
         .filter(|_| book.channel.place() == Place::Forum);
      let mut page = self.batch(book, media);
      page.pane_open(thread, Some(&book.channel));
      page.start(thread, "");
      page.out
   }

   #[must_use]
   pub fn close_thread(&mut self) -> String {
      self.above = None;
      self.in_thread = false;
      self.starter = None;
      "</div></div></section>\n".to_owned()
   }

   /// Everything after the last message or thread. Data blocks come before it.
   #[must_use]
   pub fn close(&self) -> String {
      let mut out = String::from("</div>\n");
      let nonce = Esc(&self.look.nonce).to_string();
      let people =
         serde_json::to_string(&*self.people.borrow()).unwrap_or_else(|_| "{}".to_owned());
      // Nothing a name holds may end the block.
      let people = people.replace('<', "\\u003c");
      let lang = self.look.clock.lang;
      put!(
         out,
         "<script type=\"application/json\" id=\"people\" data-id=\"{}\" data-hook=\"{}\" \
          data-copy=\"{}\">{people}</script>\n",
         lang.fact_user_id(),
         lang.fact_webhook_id(),
         lang.copy()
      );
      if self.highlight {
         put!(out, "<script nonce=\"{nonce}\">{HIGHLIGHT}</script>\n");
      }
      put!(
         out,
         "<script nonce=\"{nonce}\">{SCRIPT}</script>\n</body>\n</html>\n"
      );
      out
   }

   /// Where data blocks go: after the panels, before [`Self::close`].
   #[must_use]
   pub fn data(id: usize, mime: &str, base64: &str) -> String {
      format!(
         "<script type=\"application/x-media\" id=\"d{id}\" data-type=\"{}\">{base64}</script>\n",
         Esc(mime)
      )
   }
}

fn face(family: &str, weight: u16, style: &str, data: &str) -> String {
   format!(
      "@font-face{{font-family:\"{family}\";font-weight:{weight};font-style:{style};font-display:\
       swap;src:url(data:font/woff2;base64,{data}) format(\"woff2\")}}\n"
   )
}

/// When a message was sent.
pub(crate) fn moment(message: &Message) -> i64 {
   parse_iso(&message.timestamp).unwrap_or_else(|| snowflake_ms(&message.id))
}

/// Discord's rule for when a message gets its own avatar and name.
fn starts_group(above: &Above, message: &Message, at: i64, clock: &Clock) -> bool {
   const REPLY: u16 = 19;
   const SEVEN_MINUTES: i64 = 7 * 60_000;
   if message.has(flag::HAS_THREAD) || matches!(message.kind, 20 | 23) {
      return true;
   }
   if message.kind > 0 {
      return above.chat || message.kind == REPLY || above.application != message.application_id;
   }
   let silent = message.has(flag::SILENT);
   let was_silent = above.flags & flag::SILENT != 0;
   let pings =
      message.mention_everyone || !message.mentions.is_empty() || !message.mention_roles.is_empty();
   !above.chat
      || above.opens_post
      || above.author != message.author.id
      || (message.webhook_id.is_some() && above.username != message.author.username)
      || (above.flags ^ message.flags) & flag::EPHEMERAL != 0
      || clock.day_number(above.at) != clock.day_number(at)
      || at - above.at >= SEVEN_MINUTES
      || (silent && !was_silent)
      || (was_silent && !silent && pings)
      || above.application != message.application_id
}

/// `#general | Server`, with the part that tells tabs apart first.
fn tab_title(book: &Book) -> String {
   let title = book.title();
   let parent = book
      .channel
      .parent_id
      .as_ref()
      .and_then(|id| book.channels.get(id));
   let name = match book.channel.place() {
      Place::Direct => format!("@{title}"),
      Place::Group => title,
      Place::Thread => {
         match parent {
            Some(parent) => format!("{title} | #{}", parent.name),
            None => title,
         }
      },
      place => format!("{}{title}", place.hash()),
   };
   match &book.guild {
      Some(guild) => format!("{name} | {}", guild.name),
      None => format!("{name} | Discord"),
   }
}

impl Page<'_> {
   /// The picture in the browser's tab: the server's, the other person's, or a
   /// channel mark.
   fn tab_icon(&self) -> String {
      let url = match (&self.book.guild, self.book.channel.recipients.first()) {
         (Some(guild), _) => {
            guild.icon.as_ref().map(|hash| {
               format!(
                  "https://cdn.discordapp.com/icons/{}/{hash}.webp?size=80",
                  guild.id
               )
            })
         },
         (None, Some(user)) if self.book.channel.kind == 1 => Some(self.book.avatar(user)),
         _ => None,
      };
      match url.map(|url| self.media.find(&url, Kind::Avatar, "")) {
         Some(Src::Link(path) | Src::Stored(path)) => {
            format!("<link rel=\"icon\" href=\"{}\">", Esc(&path))
         },
         Some(Src::Inside(id)) => {
            format!("<link rel=\"icon\" href=\"{TAB_ICON}\" data-icon=\"{id}\">")
         },
         None => format!("<link rel=\"icon\" href=\"{TAB_ICON}\">"),
      }
   }

   /// The button that tells which chat this is, with names and ids.
   fn about(&mut self, channel: &Channel) {
      let lang = self.look.clock.lang;
      put!(
         self.out,
         "<details class=\"about\"><summary class=\"tool\" title=\"{0}\" \
          aria-label=\"{0}\">{1}</summary><div class=\"card\"><h2>{0}</h2><dl>",
         lang.about_chat(),
         Icon("info")
      );
      for fact in facts(channel, self.book, lang) {
         let value = Esc(&fact.value);
         put!(self.out, "<dt>{}</dt><dd>", fact.label);
         if fact.id {
            put!(
               self.out,
               "<code>{value}</code><button type=\"button\" data-copy=\"{value}\" \
                title=\"{}\">{}</button>",
               lang.copy(),
               Icon("copy")
            );
         } else {
            put!(self.out, "{value}");
         }
         self.out.push_str("</dd>");
      }
      let stamp = self.look.clock.full(self.look.now);
      put!(
         self.out,
         "<dt>{}</dt><dd>{}</dd></dl></div></details>",
         lang.fact_exported(),
         Esc(&stamp)
      );
   }

   /// A panel with its header bar: the channel itself, or a thread beside it.
   fn pane_open(&mut self, channel: &Channel, parent: Option<&Channel>) {
      let lang = self.look.clock.lang;
      let title = self.book.channel_title(channel);
      let icon = Icon(chat_icon(channel.place()));
      if parent.is_some() {
         put!(
            self.out,
            "<section class=\"pane side\" id=\"t{}\">",
            Esc(&channel.id)
         );
      } else {
         self.out.push_str("<main class=\"pane\">");
      }
      self
         .out
         .push_str("<header class=\"bar\"><div class=\"bar-name\">");
      match channel.recipients.first() {
         Some(user) if channel.kind == 1 => {
            let src = self.src(&self.book.avatar(user), Kind::Avatar, "");
            put!(self.out, "<img class=\"bar-av\" alt=\"\"{src}>");
         },
         _ => put!(self.out, "<span class=\"bar-icon\">{icon}</span>"),
      }
      put!(self.out, "<h1>{}</h1>", Esc(&title));
      if let Some(topic) = channel
         .topic
         .as_deref()
         .filter(|topic| !topic.trim().is_empty())
      {
         self
            .out
            .push_str("<i class=\"bar-dot\"></i><div class=\"topic md\">");
         self.inline(topic);
         self.out.push_str("</div>");
      }
      self.out.push_str("</div><div class=\"tools\">");
      self.about(channel);
      if parent.is_some() {
         put!(
            self.out,
            "<a class=\"tool\" href=\"#\" data-close title=\"{}\">{}</a>",
            lang.close(),
            Icon("close")
         );
      } else {
         put!(
            self.out,
            "<button class=\"tool\" type=\"button\" data-themes title=\"{}\">{}</button><label \
             class=\"find\"><input type=\"search\" placeholder=\"{}\" \
             aria-label=\"{2}\"><output></output>{}</label>",
            lang.theme(),
            Icon("palette"),
            lang.search(),
            Icon("search"),
         );
      }
      self
         .out
         .push_str("</div></header><div class=\"scroll\"><div class=\"log\">\n");
   }

   /// The greeting at the top of a channel.
   fn start(&mut self, channel: &Channel, note: &str) {
      let lang = self.look.clock.lang;
      let title = self.book.channel_title(channel);
      let name = Esc(&title);
      self.out.push_str("<div class=\"start\">");
      match (channel.place(), channel.recipients.first()) {
         (Place::Direct, Some(user)) => {
            let src = self.src(&self.book.avatar(user), Kind::Avatar, "");
            put!(
               self.out,
               "<img class=\"start-av\" alt=\"\"{src}><h2>{name}</h2>"
            );
            let text = lang
               .start_direct()
               .replace("{name}", &format!("<b>{name}</b>"));
            put!(self.out, "<p>{text}</p>");
         },
         (Place::Group, _) => {
            let text = lang
               .start_group()
               .replace("{name}", &format!("<b>{name}</b>"));
            put!(
               self.out,
               "<span class=\"start-icon\">{}</span><h2>{name}</h2><p>{text}</p>",
               Icon("group")
            );
         },
         (Place::Thread, _) => {
            put!(
               self.out,
               "<span class=\"start-icon\">{}</span><h2>{name}</h2>",
               Icon("thread")
            );
            if let Some(owner) = channel
               .owner_id
               .as_deref()
               .and_then(|id| self.book.user(id))
            {
               self.out.push_str("<p>");
               let (before, after) = lang
                  .started_by()
                  .split_once("{user}")
                  .unwrap_or((lang.started_by(), ""));
               put!(self.out, "{before}");
               self.name(owner, "b", "");
               put!(self.out, "{after}</p>");
            }
         },
         (place, _) => {
            let name = format!("{}{name}", place.hash());
            let welcome = lang.start_title().replace("{name}", &name);
            let text = lang.start_text().replace("{name}", &name);
            let icon = Icon(chat_icon(place));
            put!(
               self.out,
               "<span class=\"start-icon\">{icon}</span><h2>{welcome}</h2><p>{text}</p>"
            );
         },
      }
      if !note.is_empty() {
         put!(self.out, "<p class=\"note\">{}</p>", Esc(note));
      }
      self.out.push_str("</div>\n");
   }
}
