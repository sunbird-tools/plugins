//! Pictures, videos, audio, voice messages, files and stickers.

use std::fmt::Write as _;

use super::{
   Esc,
   Icon,
   Kind,
   Page,
   put,
};
use crate::{
   base64,
   model::{
      Attachment,
      EmbedMedia,
      Sticker,
   },
   time::duration,
};

const SPOILER: u64 = 1 << 3;

/// A picture or video in a message, wherever it came from.
pub(crate) struct Visual<'a> {
   pub url:     &'a str,
   /// Where a click leads, when that isn't the picture itself.
   pub full:    &'a str,
   pub name:    &'a str,
   pub alt:     &'a str,
   pub width:   f64,
   pub height:  f64,
   pub video:   bool,
   pub spoiler: bool,
   pub size:    u64,
}

impl<'a> Visual<'a> {
   pub fn of(media: &'a EmbedMedia, alt: Option<&'a str>, spoiler: bool) -> Self {
      let url = media
         .proxy_url
         .as_deref()
         .filter(|url| !url.is_empty())
         .unwrap_or(&media.url);
      let name = file_name(&media.url);
      let kind = media.content_type.as_deref().unwrap_or_default();
      Self {
         url,
         full: url,
         name,
         alt: alt.unwrap_or_default(),
         width: media.width.unwrap_or(0.0),
         height: media.height.unwrap_or(0.0),
         video: kind.starts_with("video/") || is_video(name),
         spoiler,
         size: 0,
      }
   }
}

/// The last part of a web address, without its query.
pub(crate) fn file_name(url: &str) -> &str {
   let path = url.split(['?', '#']).next().unwrap_or(url);
   path.rsplit('/').next().unwrap_or(path)
}

fn extension(name: &str) -> String {
   name
      .rsplit_once('.')
      .map(|(_, end)| end.to_ascii_lowercase())
      .unwrap_or_default()
}

fn is_video(name: &str) -> bool {
   matches!(extension(name).as_str(), "mp4" | "webm" | "mov" | "m4v")
}

fn is_image(name: &str) -> bool {
   matches!(
      extension(name).as_str(),
      "png" | "jpg" | "jpeg" | "webp" | "gif" | "heic" | "heif" | "avif" | "dng" | "jfif"
   )
}

fn is_audio(file: &Attachment) -> bool {
   matches!(
      extension(&file.filename).as_str(),
      "mp3" | "ogg" | "opus" | "wav" | "flac" | "m4a" | "aac"
   ) || file
      .content_type
      .as_deref()
      .is_some_and(|kind| kind.starts_with("audio/"))
}

/// Files Discord shows the first lines of.
#[must_use]
pub fn previews_text(name: &str) -> bool {
   const TEXT: &[&str] = &[
      "txt",
      "log",
      "md",
      "json",
      "js",
      "ts",
      "tsx",
      "jsx",
      "css",
      "html",
      "htm",
      "xml",
      "yml",
      "yaml",
      "toml",
      "ini",
      "cfg",
      "conf",
      "py",
      "rs",
      "c",
      "h",
      "cpp",
      "hpp",
      "cs",
      "java",
      "kt",
      "go",
      "rb",
      "php",
      "lua",
      "sh",
      "bat",
      "ps1",
      "sql",
      "csv",
      "diff",
      "patch",
      "swift",
      "dart",
      "r",
      "scss",
      "less",
      "vue",
      "svelte",
      "gradle",
      "properties",
      "tex",
   ];
   TEXT.contains(&extension(name).as_str())
}

/// The drawing beside a file's name, picked the way Discord picks it.
fn file_icon(file: &Attachment) -> &'static str {
   match extension(&file.filename).as_str() {
      _ if file
         .content_type
         .as_deref()
         .is_some_and(|kind| kind.contains("photoshop")) =>
      {
         "ps"
      },
      "psd" => "ps",
      "svg" | "html" | "xhtml" | "htm" | "xml" | "xsd" | "css" | "styl" => "webcode",
      "pdf" => "acrobat",
      "ae" => "ae",
      "sketch" => "sketch",
      "ai" => "ai",
      "rar" | "zip" | "7z" | "tar" | "gz" => "archive",
      "cpp" | "cc" | "c" | "h" | "hpp" | "mm" | "m" | "json" | "js" | "ts" | "rb" | "rake"
      | "py" | "asm" | "fs" | "cgi" | "bat" | "rss" | "java" | "lua" | "php" | "bash" | "sh"
      | "yaml" | "ex" | "exs" | "ml" | "rs" => "code",
      "txt" | "rtf" | "doc" | "docx" | "md" | "pages" | "ppt" | "pptx" | "pptm" | "key" | "log" => {
         "document"
      },
      "xls" | "xlsx" | "numbers" | "csv" => "spreadsheet",
      "mp3" | "ogg" | "opus" | "wav" | "aiff" | "flac" => "audio",
      _ if is_image(&file.filename) => "image",
      _ if is_video(&file.filename) => "video",
      _ => "unknown",
   }
}

/// `1.21 MB`, as Discord writes sizes.
pub(crate) fn file_size(bytes: u64) -> String {
   const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
   let (mut size, mut unit) = (bytes as f64, 0);
   while size >= 1024.0 && unit < UNITS.len() - 1 {
      size /= 1024.0;
      unit += 1;
   }
   if unit == 0 {
      format!("{bytes} bytes")
   } else {
      format!("{size:.2} {}", UNITS[unit])
   }
}

/// The largest size with the same shape that fits, never larger than the
/// original.
pub(crate) fn fit(width: f64, height: f64, max_width: f64, max_height: f64) -> (u32, u32) {
   if width <= 0.0 || height <= 0.0 {
      return (0, 0);
   }
   let scale = (max_width / width).min(max_height / height).min(1.0);
   (
      (width * scale).round().max(1.0) as u32,
      (height * scale).round().max(1.0) as u32,
   )
}

impl Page<'_> {
   pub fn attachments(&mut self, files: &[Attachment]) {
      let visual = |file: &&Attachment| {
         file.width.is_some_and(|width| width > 0.0)
            && file.height.is_some_and(|height| height > 0.0)
            && (is_image(&file.filename) || is_video(&file.filename))
      };
      let visuals: Vec<_> = files
         .iter()
         .filter(visual)
         .map(|file| {
            Visual {
               url:     &file.url,
               full:    &file.url,
               name:    &file.filename,
               alt:     file.description.as_deref().unwrap_or_default(),
               width:   file.width.unwrap_or(0.0),
               height:  file.height.unwrap_or(0.0),
               video:   is_video(&file.filename),
               spoiler: spoiler(file),
               size:    file.size,
            }
         })
         .collect();
      self.mosaic(&visuals);
      let others: Vec<_> = files.iter().filter(|file| !visual(file)).collect();
      if others.is_empty() {
         return;
      }
      self.out.push_str("<div class=\"files\">");
      for file in others {
         let hide = spoiler(file);
         if hide {
            self.cover_open();
         }
         if file.waveform.is_some() {
            self.voice(file);
         } else if is_audio(file) {
            self.audio(file);
         } else {
            self.file(file);
         }
         if hide {
            self.cover_close();
         }
      }
      self.out.push_str("</div>");
   }

   /// Pictures side by side, in the rows Discord arranges them in.
   pub fn mosaic(&mut self, items: &[Visual<'_>]) {
      match items {
         [] => {},
         [only] => self.single(only, 550.0, 350.0),
         _ => {
            self.out.push_str("<div class=\"mosaic\">");
            // Whatever doesn't fill a row of three goes above, larger.
            let (top, rest) = match items.len() {
               2..=4 => (items.len(), 0),
               count => (count % 3, count - count % 3),
            };
            let (top, rest) = items.split_at(top.min(items.len() - rest));
            if !top.is_empty() {
               put!(self.out, "<div class=\"row n{}\">", top.len());
               for item in top {
                  self.tile(item);
               }
               self.out.push_str("</div>");
            }
            if !rest.is_empty() {
               self.out.push_str("<div class=\"row thirds\">");
               for item in rest {
                  self.tile(item);
               }
               self.out.push_str("</div>");
            }
            self.out.push_str("</div>");
         },
      }
   }

   fn tile(&mut self, item: &Visual<'_>) {
      let cover = if item.spoiler { " cover hid" } else { "" };
      put!(
         self.out,
         "<div class=\"tile{cover}\"{}>",
         if item.spoiler {
            " role=\"button\" tabindex=\"0\""
         } else {
            ""
         }
      );
      self.visual(item, 0, 0);
      if item.spoiler {
         self.warning();
      }
      self.out.push_str("</div>");
   }

   /// One picture or video at its own shape.
   pub fn single(&mut self, item: &Visual<'_>, max_width: f64, max_height: f64) {
      let (width, height) = fit(item.width, item.height, max_width, max_height);
      let shape = if width > 0 {
         format!(" style=\"width:{width}px;aspect-ratio:{width}/{height}\"")
      } else {
         String::new()
      };
      let cover = if item.spoiler { " cover hid" } else { "" };
      let button = if item.spoiler {
         " role=\"button\" tabindex=\"0\""
      } else {
         ""
      };
      put!(self.out, "<div class=\"shot{cover}\"{shape}{button}>");
      self.visual(item, width, height);
      if item.spoiler {
         self.warning();
      }
      self.out.push_str("</div>");
   }

   fn visual(&mut self, item: &Visual<'_>, width: u32, height: u32) {
      let alt = Esc(item.alt);
      if item.video {
         let src = self.src(item.url, Kind::Video, item.name);
         put!(
            self.out,
            "<div class=\"film\" data-player><video preload=\"metadata\" playsinline \
             aria-label=\"{alt}\"{src}></video>"
         );
         self.out.push_str("<div class=\"film-top\"><div>");
         put!(self.out, "<b>{}</b>", Esc(item.name));
         if item.size > 0 {
            put!(self.out, "<small>{}</small>", file_size(item.size));
         }
         let href = self.href(item.full, Kind::Video, item.name);
         let label = self.look.clock.lang.download();
         put!(
            self.out,
            "</div><a title=\"{label}\" download{href}>{}</a></div>",
            Icon("download")
         );
         put!(
            self.out,
            "<button class=\"big-play\" type=\"button\" data-play aria-label=\"{}\">{}</button>",
            self.look.clock.lang.play(),
            Icon("play")
         );
         self.controls(true);
         self.out.push_str("</div>");
         return;
      }
      let src = self.src(item.url, Kind::Image, item.name);
      let size = if width > 0 {
         format!(" width=\"{width}\" height=\"{height}\"")
      } else {
         String::new()
      };
      put!(
         self.out,
         "<img class=\"pic\" data-zoom alt=\"{alt}\" loading=\"lazy\"{size}{src}>"
      );
   }

   fn cover_open(&mut self) {
      self
         .out
         .push_str("<div class=\"cover hid\" role=\"button\" tabindex=\"0\"><div>");
   }

   fn cover_close(&mut self) {
      self.out.push_str("</div>");
      self.warning();
      self.out.push_str("</div>");
   }

   pub fn warning(&mut self) {
      put!(
         self.out,
         "<span class=\"warn\">{}</span>",
         self.look.clock.lang.spoiler()
      );
   }

   /// The bar under a video or song.
   fn controls(&mut self, video: bool) {
      let lang = self.look.clock.lang;
      put!(
         self.out,
         "<div class=\"ctl\"><button type=\"button\" data-play \
          aria-label=\"{}\">{}{}</button><span class=\"clock\"><i data-now>0:00</i>/<i \
          data-all>0:00</i></span><div class=\"seek\" data-seek><i><b></b></i></div><button \
          type=\"button\" data-mute aria-label=\"{}\">{}</button>",
         lang.play(),
         Icon("play"),
         Icon("pause"),
         lang.mute(),
         Icon("voice"),
      );
      if video {
         put!(
            self.out,
            "<button type=\"button\" data-full aria-label=\"{}\">{}</button>",
            lang.fullscreen(),
            Icon("maximize")
         );
      }
      self.out.push_str("</div>");
   }

   fn audio(&mut self, file: &Attachment) {
      let name = shown_name(file);
      let src = self.src(&file.url, Kind::Audio, &file.filename);
      let href = self.href(&file.url, Kind::Audio, &file.filename);
      put!(
         self.out,
         "<div class=\"song\" data-player><audio preload=\"metadata\"{src}></audio><div \
          class=\"song-top\"><svg class=\"file-icon\" aria-hidden=\"true\"><use \
          href=\"#f-audio\"/></svg><div><a class=\"file-name\" \
          download{href}>{}</a><small>{}</small></div><a class=\"get\" title=\"{}\" \
          download{href}>{}</a></div>",
         Esc(&name),
         file_size(file.size),
         self.look.clock.lang.download(),
         Icon("download"),
      );
      self.controls(false);
      self.out.push_str("</div>");
   }

   fn voice(&mut self, file: &Attachment) {
      let secs = file.duration_secs.unwrap_or(0.0);
      let src = self.src(&file.url, Kind::Audio, &file.filename);
      let lang = self.look.clock.lang;
      let (width, path) = wave(file.waveform.as_deref().unwrap_or_default(), secs);
      put!(
         self.out,
         "<div class=\"voice\" data-player data-secs=\"{secs}\"><audio \
          preload=\"none\"{src}></audio><span class=\"ripple\"><i></i></span><button \
          class=\"play\" type=\"button\" data-play aria-label=\"{}\">{}{}</button><div \
          class=\"wave\" data-seek style=\"width:{width}px\"><svg width=\"{width}\" height=\"32\" \
          aria-hidden=\"true\"><path d=\"{path}\"/><path class=\"done\" \
          d=\"{path}\"/></svg></div><span class=\"left\" data-left>{}</span><button \
          class=\"rate\" type=\"button\" data-rate>1X</button><button class=\"vol\" \
          type=\"button\" data-mute aria-label=\"{}\">{}</button></div>",
         lang.play(),
         Icon("play"),
         Icon("pause"),
         duration(secs),
         lang.mute(),
         Icon("voice"),
      );
   }

   fn file(&mut self, file: &Attachment) {
      let name = shown_name(file);
      let href = self.href(&file.url, Kind::File, &file.filename);
      let lang = self.look.clock.lang;
      let size = file_size(file.size);
      if previews_text(&file.filename)
         && let Some(text) = self.media.text(&file.url)
      {
         let language = extension(&file.filename);
         self.highlight = true;
         let long = text.lines().count() > 6;
         put!(
            self.out,
            "<div class=\"peek{}\"><pre><code data-lang=\"{}\">{}</code></pre><div \
             class=\"peek-foot\">",
            if long { " short" } else { "" },
            Esc(&language),
            Esc(text.trim_end())
         );
         if long {
            put!(
               self.out,
               "<button class=\"more\" type=\"button\" data-more aria-label=\"{}\">{}</button>",
               lang.expand(),
               Icon("down")
            );
         }
         put!(
            self.out,
            "<div><span>{}</span><small>{size}</small></div><a title=\"{}\" \
             download{href}>{}</a></div></div>",
            Esc(&name),
            lang.download(),
            Icon("download")
         );
         return;
      }
      put!(
         self.out,
         "<div class=\"file\"><svg class=\"file-icon\" aria-hidden=\"true\"><use \
          href=\"#f-{}\"/></svg><div><a class=\"file-name\" \
          download{href}>{}</a><small>{size}</small></div><a class=\"get\" title=\"{}\" \
          download{href}>{}</a></div>",
         file_icon(file),
         Esc(&name),
         lang.download(),
         Icon("download"),
      );
   }

   pub fn stickers(&mut self, stickers: &[Sticker]) {
      for sticker in stickers {
         let name = Esc(&sticker.name);
         // Lottie stickers are animations in their own format. Discord has no
         // still of them, so their name stands in.
         if sticker.format_type == 3 {
            put!(
               self.out,
               "<div class=\"sticker lottie\" title=\"{name}\">{}<span>{name}</span></div>",
               Icon("sticker")
            );
            continue;
         }
         let url = if sticker.format_type == 4 {
            format!("https://media.discordapp.net/stickers/{}.gif", sticker.id)
         } else {
            format!(
               "https://media.discordapp.net/stickers/{}.png?size=320&passthrough=true",
               sticker.id
            )
         };
         let src = self.src(&url, Kind::Image, &sticker.name);
         put!(
            self.out,
            "<img class=\"sticker\" alt=\"{name}\" title=\"{name}\" loading=\"lazy\"{src}>"
         );
      }
   }
}

fn spoiler(file: &Attachment) -> bool {
   file.flags & SPOILER != 0 || file.filename.starts_with("SPOILER_")
}

/// The name Discord shows: the title someone gave the file keeps its extension.
fn shown_name(file: &Attachment) -> String {
   match file.title.as_deref().filter(|title| !title.is_empty()) {
      Some(title) => {
         match file.filename.rsplit_once('.') {
            Some((_, end)) => format!("{title}.{end}"),
            None => title.to_owned(),
         }
      },
      None => file.filename.trim_start_matches("SPOILER_").to_owned(),
   }
}

/// The bars of a voice message as one line, and how wide they stand.
fn wave(data: &str, secs: f64) -> (u32, String) {
   const PITCH: f64 = 6.0;
   let room = if secs <= 0.5 {
      40.0
   } else if secs >= 45.0 {
      294.0
   } else {
      (secs - 0.5) / 44.5 * 254.0 + 40.0
   };
   let width = PITCH.mul_add(((room + 4.0) / PITCH).floor(), -4.0) as u32;
   let count = (width as usize + 4) / 6;
   let levels: Vec<f64> = base64::decode(data)
      .into_iter()
      .map(|byte| f64::from(byte) / 255.0)
      .collect();
   let mut path = String::new();
   for bar in 0..count {
      let level = if levels.is_empty() {
         0.0
      } else if levels.len() <= count {
         // Few samples are stretched across all bars.
         let at = bar as f64 * (levels.len() - 1) as f64 / (count.max(2) - 1) as f64;
         let (low, high) = (at.floor() as usize, at.ceil() as usize);
         let high = high.min(levels.len() - 1);
         (levels[high] - levels[low]).mul_add(at.fract(), levels[low])
      } else {
         let from = bar * levels.len() / count;
         let to = ((bar + 1) * levels.len() / count).max(from + 1);
         levels[from..to].iter().sum::<f64>() / (to - from) as f64
      };
      let height = 22.0f64.mul_add(level, 2.0);
      // The round ends of the line add a pixel above and below.
      let length = (height - 2.0).max(0.01);
      put!(
         path,
         "M{} {:.1}v{:.2}",
         bar * 6 + 1,
         16.0 - length / 2.0,
         length
      );
   }
   (width, path)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn sizes_and_names() {
      assert_eq!(file_size(512), "512 bytes");
      assert_eq!(file_size(1_269_000), "1.21 MB");
      assert_eq!(fit(1920.0, 1080.0, 550.0, 350.0), (550, 309));
      assert_eq!(fit(100.0, 50.0, 550.0, 350.0), (100, 50));
      assert_eq!(fit(0.0, 50.0, 550.0, 350.0), (0, 0));
      assert_eq!(file_name("https://a.b/c/d.png?ex=1#x"), "d.png");
   }

   #[test]
   fn waves_fit_their_length() {
      assert_eq!(wave("", 0.0).0, 38);
      assert_eq!(wave("", 60.0).0, 290);
      let (width, path) = wave("AP8A/w==", 10.0);
      assert_eq!(path.matches('M').count(), (width as usize + 4) / 6);
      assert!(path.starts_with("M1 "));
   }
}
