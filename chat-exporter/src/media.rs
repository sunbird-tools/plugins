//! Pictures, files and fonts for the page.

use std::{
   cell::RefCell,
   collections::HashMap,
   future::{
      Future,
      poll_fn,
   },
   pin::Pin,
   task::Poll,
};

use transcript::{
   base64,
   html::{
      Font,
      Html,
      Kind,
      Media,
      Src,
      Want,
      previews_text,
   },
   model::Message,
};

use crate::{
   choice::Keep,
   discord::Fail,
   files::File,
   sunbird::plugin::http::{
      Method,
      Request,
      fetch,
   },
};

/// How many files are fetched at once.
const AT_ONCE: usize = 6;
/// And how many bytes at once, so a channel full of videos fits into memory.
const BATCH_LIMIT: u64 = 64 << 20;
/// Text files up to this size show their content, as in Discord.
const TEXT_LIMIT: u64 = 100_000;

/// Runs several waits at once and answers them in order.
async fn together<T>(waits: impl Iterator<Item = impl Future<Output = T>>) -> Vec<T> {
   let mut slots: Vec<(Option<Pin<Box<_>>>, Option<T>)> =
      waits.map(|wait| (Some(Box::pin(wait)), None)).collect();
   poll_fn(|context| {
      let mut waiting = false;
      for (wait, done) in &mut slots {
         if let Some(running) = wait {
            match running.as_mut().poll(context) {
               Poll::Ready(value) => {
                  *done = Some(value);
                  *wait = None;
               },
               Poll::Pending => waiting = true,
            }
         }
      }
      if waiting {
         Poll::Pending
      } else {
         Poll::Ready(())
      }
   })
   .await;
   slots.into_iter().filter_map(|(_, done)| done).collect()
}

struct Fetched {
   mime:  String,
   bytes: Vec<u8>,
}

async fn get(url: String) -> Option<Fetched> {
   if !url.starts_with("https://") {
      return None;
   }
   let request = || {
      Request {
         method:  Method::Get,
         url:     url.clone(),
         headers: Vec::new(),
         body:    None,
      }
   };
   for _ in 0..2 {
      match fetch(request()).await {
         Ok(answer) if answer.status == 200 => {
            let mime = answer
               .headers
               .iter()
               .find(|(name, _)| name.eq_ignore_ascii_case("content-type"));
            let mime = mime.map_or("", |(_, mime)| {
               mime.split(';').next().unwrap_or_default().trim()
            });
            return Some(Fetched {
               mime:  mime.to_owned(),
               bytes: answer.body,
            });
         },
         // Gone, or not for us. Asking again won't help.
         Ok(answer) if answer.status < 500 && answer.status != 429 => return None,
         _ => {},
      }
   }
   None
}

/// gg sans and gg mono, which Discord serves to every visitor. The page falls
/// back to system fonts for the ones that don't arrive.
const FONTS: [(&str, u16, bool, &str); 10] = [
   ("gg sans", 400, false, "66d715454104d24e"),
   ("gg sans", 400, true, "dd24010f3cf7def7"),
   ("gg sans", 500, false, "b272b33815319bae"),
   ("gg sans", 600, false, "2df2c3ff74408972"),
   ("gg sans", 600, true, "d5d789aeb6282532"),
   ("gg sans", 700, false, "189422196a4f8b53"),
   ("gg sans", 700, true, "ce3b8055f5114434"),
   ("gg sans", 800, false, "b2fdbe507d6ce9ef"),
   ("gg mono", 400, false, "249d0a057895c668"),
   ("gg mono", 700, false, "45efa6936fdfb918"),
];

/// One font file, ready to go into a page.
pub async fn font_file(url: &str) -> Option<String> {
   let found = get(url.to_owned()).await?;
   // A font that moved answers with Discord's start page.
   found
      .bytes
      .starts_with(b"wOF2")
      .then(|| base64::encode(&found.bytes))
}

pub async fn fonts() -> Vec<Font> {
   let waits = FONTS.iter().map(|&(family, weight, italic, hash)| {
      async move {
         let data = font_file(&format!("https://discord.com/assets/{hash}.woff2")).await?;
         Some(Font {
            family,
            weight,
            italic,
            data,
         })
      }
   });
   together(waits).await.into_iter().flatten().collect()
}

/// Knows where every file of the transcript went.
pub struct Shelf {
   keep:              Keep,
   largest:           u64,
   places:            HashMap<String, Src>,
   texts:             HashMap<String, String>,
   pub last_messages: HashMap<String, Message>,
   blocks:            usize,
   /// Whether the page's head is written. Files inside the page wait in `held`
   /// until then.
   began:             bool,
   held:              String,
   pub saved:         u64,
   pub missed:        u64,
}

impl Media for Shelf {
   fn find(&self, url: &str, _: Kind, _: &str) -> Src {
      self
         .places
         .get(url)
         .cloned()
         .unwrap_or_else(|| Src::Link(url.to_owned()))
   }

   fn text(&self, url: &str) -> Option<&str> {
      self.texts.get(url).map(String::as_str)
   }

   fn last_message(&self, thread: &str) -> Option<&Message> {
      self.last_messages.get(thread)
   }
}

/// Notes which files a piece of the page still needs.
pub struct Dry<'a> {
   shelf: &'a Shelf,
   wants: RefCell<Vec<Want>>,
}

impl Dry<'_> {
   pub fn take(self) -> Vec<Want> {
      self.wants.into_inner()
   }
}

impl Media for Dry<'_> {
   fn find(&self, url: &str, kind: Kind, name: &str) -> Src {
      let mut wants = self.wants.borrow_mut();
      if !self.shelf.places.contains_key(url) && !wants.iter().any(|want| want.url == url) {
         wants.push(Want {
            url: url.to_owned(),
            kind,
            name: name.to_owned(),
         });
      }
      Src::Link(url.to_owned())
   }

   fn text(&self, url: &str) -> Option<&str> {
      self.shelf.text(url)
   }

   fn last_message(&self, thread: &str) -> Option<&Message> {
      self.shelf.last_message(thread)
   }
}

impl Shelf {
   pub fn new(keep: Keep, largest: u64) -> Self {
      Self {
         keep,
         largest,
         places: HashMap::new(),
         texts: HashMap::new(),
         last_messages: HashMap::new(),
         blocks: 0,
         began: false,
         held: String::new(),
         saved: 0,
         missed: 0,
      }
   }

   /// Whether files land next to the page.
   pub fn fills_folder(&self) -> bool {
      self.keep == Keep::Folder
   }

   pub const fn dry(&self) -> Dry<'_> {
      Dry {
         shelf: self,
         wants: RefCell::new(Vec::new()),
      }
   }

   /// Fetches the small text files whose content the page shows.
   pub async fn read_texts(&mut self, messages: &[Message]) {
      self.texts.clear();
      let files = messages.iter().flat_map(|message| {
         let inner = message
            .message_snapshots
            .iter()
            .flat_map(|snapshot| &snapshot.message.attachments);
         message.attachments.iter().chain(inner)
      });
      let urls: Vec<_> = files
         .filter(|file| previews_text(&file.filename) && file.size <= TEXT_LIMIT)
         .map(|file| file.url.clone())
         .collect();
      for urls in urls.chunks(AT_ONCE) {
         let waits = urls.iter().map(|url| get(url.clone()));
         for (url, found) in urls.iter().zip(together(waits).await) {
            if let Some(found) = found {
               self.texts.insert(
                  url.clone(),
                  String::from_utf8_lossy(&found.bytes).into_owned(),
               );
            }
         }
      }
   }

   /// Fetches files and puts them where the user wants them. What can't be
   /// fetched stays a link. `tick` runs between batches and can end the export.
   pub async fn stock(
      &mut self,
      wants: Vec<Want>,
      sizes: &HashMap<String, u64>,
      file: &mut File,
      tick: &dyn Fn() -> Result<(), Fail>,
   ) -> Result<(), Fail> {
      if self.keep == Keep::Online {
         return Ok(());
      }
      let size = |want: &Want| sizes.get(&want.url).copied().unwrap_or(0);
      let mut rest = wants.into_iter().peekable();
      while rest.peek().is_some() {
         tick()?;
         let (mut batch, mut weight) = (Vec::new(), 0);
         while batch.len() < AT_ONCE
            && let Some(want) =
               rest.next_if(|want| batch.is_empty() || weight + size(want) <= BATCH_LIMIT)
         {
            if size(&want) > self.largest {
               self.leave(&want);
               continue;
            }
            weight += size(&want);
            batch.push(want);
         }
         let waits = batch.iter().map(|want| get(want.url.clone()));
         for (want, found) in batch.iter().zip(together(waits).await) {
            match found.filter(|found| found.bytes.len() as u64 <= self.largest) {
               Some(found) => self.put(want, &found, file).await?,
               None => self.leave(want),
            }
         }
      }
      Ok(())
   }

   fn leave(&mut self, want: &Want) {
      self.missed += 1;
      self
         .places
         .insert(want.url.clone(), Src::Link(want.url.clone()));
   }

   async fn put(&mut self, want: &Want, found: &Fetched, file: &mut File) -> Result<(), Fail> {
      let place = if self.keep == Keep::Inside {
         self.blocks += 1;
         let block = Html::data(
            self.blocks,
            &mime(&found.mime, want),
            &base64::encode(&found.bytes),
         );
         if self.began {
            file.write(&block).await?;
         } else {
            self.held += &block;
         }
         Src::Inside(self.blocks)
      } else {
         Src::Stored(percent(
            &file.attach(&name(want, &found.mime), &found.bytes).await?,
         ))
      };
      self.saved += 1;
      self.places.insert(want.url.clone(), place);
      Ok(())
   }

   /// The page's head is on disk, so files can go into its body from now on.
   pub async fn begin(&mut self, file: &File) -> Result<(), Fail> {
      self.began = true;
      file.write(&std::mem::take(&mut self.held)).await
   }
}

/// A file's type. Anything a browser could run as a page is only ever a
/// download.
fn mime(answered: &str, want: &Want) -> String {
   let media = ["image/", "video/", "audio/"]
      .iter()
      .any(|kind| answered.starts_with(kind));
   if media || (want.kind == Kind::File && answered == "application/pdf") {
      return answered.to_owned();
   }
   match want.kind {
      Kind::Avatar | Kind::Emoji | Kind::Image => "image/png".to_owned(),
      Kind::Video => "video/mp4".to_owned(),
      Kind::Audio => "audio/mpeg".to_owned(),
      Kind::File => "application/octet-stream".to_owned(),
   }
}

/// What a saved file is called.
fn name(want: &Want, mime: &str) -> String {
   let path = want.url.split(['?', '#']).next().unwrap_or_default();
   let last = path.rsplit('/').next().unwrap_or_default();
   let attached = !want.name.is_empty() && !matches!(want.kind, Kind::Avatar | Kind::Emoji);
   let name = if attached { want.name.as_str() } else { last };
   let has_extension = name.rsplit_once('.').is_some_and(|(stem, end)| {
      !stem.is_empty()
         && (1..=5).contains(&end.len())
         && end.bytes().all(|byte| byte.is_ascii_alphanumeric())
   });
   if has_extension {
      return name.to_owned();
   }
   let extension = match mime {
      "image/png" => "png",
      "image/jpeg" => "jpg",
      "image/gif" => "gif",
      "image/webp" => "webp",
      "image/svg+xml" => "svg",
      "video/mp4" => "mp4",
      "video/webm" => "webm",
      "audio/ogg" => "ogg",
      "audio/mpeg" => "mp3",
      _ => return name.to_owned(),
   };
   format!("{name}.{extension}")
}

/// Writes a file name so that it works in a link.
fn percent(name: &str) -> String {
   use std::fmt::Write as _;
   name.bytes().fold(String::new(), |mut out, byte| {
      if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
         out.push(char::from(byte));
      } else {
         let _ = write!(out, "%{byte:02X}");
      }
      out
   })
}
