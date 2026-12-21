//! Embeds: link previews, GIFs, videos and what bots post.

use std::fmt::Write as _;

use super::{
   Esc,
   Icon,
   Kind,
   Page,
   media::{
      Visual,
      file_name,
      fit,
   },
   put,
};
use crate::{
   model::{
      Embed,
      EmbedMedia,
   },
   time::parse_iso,
};

impl Page<'_> {
   pub fn embeds(&mut self, embeds: &[Embed]) {
      for (at, embed) in embeds.iter().enumerate() {
         // Embeds that share a link are one embed with several pictures.
         let same = |other: &&Embed| embed.url.is_some() && other.url == embed.url;
         if embeds[..at].iter().any(|other| same(&other)) {
            continue;
         }
         let more: Vec<_> = embeds[at + 1..]
            .iter()
            .filter(same)
            .filter_map(|other| other.image.as_ref())
            .collect();
         self.embed(embed, &more);
      }
   }

   fn embed(&mut self, embed: &Embed, more: &[&EmbedMedia]) {
      let kind = embed.kind.as_str();
      if matches!(kind, "poll_result" | "auto_moderation_message") {
         return;
      }
      let drawn = |media: &&EmbedMedia| media.width > Some(0.0) && media.height > Some(0.0);
      let thumbnail = embed.thumbnail.as_ref().filter(drawn);
      // Articles and plain pictures bring their picture as a thumbnail, but
      // show it large.
      let large = matches!(kind, "article" | "image");
      let image = embed
         .image
         .as_ref()
         .filter(drawn)
         .or(thumbnail.filter(|_| large));
      let video = embed.video.as_ref().filter(drawn);
      let (max_width, max_height) = limits(embed);
      if let (Some(video), "gifv") = (video, kind) {
         return self.gif(embed, video);
      }
      // A link to nothing but a picture or video shows just that, without a
      // card.
      let bare = kind != "rich" && embed.author.is_none() && embed.title.is_none();
      if bare && let Some(video) = video {
         return self.embed_video(embed, video, max_width, max_height);
      }
      if bare && let Some(image) = image {
         return self.single(&Visual::of(image, None, false), max_width, max_height);
      }
      let images: Vec<_> = image.into_iter().chain(more.iter().copied()).collect();
      let shown = video.is_some() || !images.is_empty();
      let side = if kind == "rich" {
         video.is_none()
      } else {
         !shown
      };
      let side = thumbnail.filter(|_| side && !large);
      let width = images.first().copied().or(video).map(|media| {
         fit(
            media.width.unwrap_or(0.0),
            media.height.unwrap_or(0.0),
            max_width,
            max_height,
         )
         .0
      });
      let limit = match width {
         Some(width) if kind == "video" || width >= 300 => Some(width + 32),
         _ if images.len() > 1 => Some(520),
         _ => None,
      };
      self.out.push_str("<div class=\"embed\" style=\"");
      if let Some(colour) = embed.color {
         put!(
            self.out,
            "border-left-color:{};",
            super::markup::hex(colour)
         );
      }
      if let Some(limit) = limit {
         put!(self.out, "max-width:{limit}px");
      }
      put!(
         self.out,
         "\"><div class=\"grid{}\">",
         if side.is_some() { " with-thumb" } else { "" }
      );
      self.embed_text(embed);
      if shown {
         self.out.push_str("<div class=\"em-media\">");
         if let Some(video) = video {
            self.embed_video(embed, video, max_width, max_height);
         } else if images.len() > 1 {
            let visuals: Vec<_> = images
               .iter()
               .map(|image| Visual::of(image, None, false))
               .collect();
            self.mosaic(&visuals);
         } else {
            self.single(&Visual::of(images[0], None, false), max_width, max_height);
         }
         self.out.push_str("</div>");
      }
      if let Some(image) = side {
         let (width, height) = fit(
            image.width.unwrap_or(80.0),
            image.height.unwrap_or(80.0),
            80.0,
            80.0,
         );
         let visual = Visual::of(image, None, false);
         let src = self.src(visual.url, Kind::Image, visual.name);
         put!(
            self.out,
            "<img class=\"em-thumb\" data-zoom alt=\"\" loading=\"lazy\" width=\"{width}\" \
             height=\"{height}\"{src}>"
         );
      }
      self.embed_foot(embed);
      self.out.push_str("</div></div>");
   }

   fn embed_text(&mut self, embed: &Embed) {
      if let Some(provider) = &embed.provider
         && let Some(name) = provider.name.as_deref().filter(|name| !name.is_empty())
      {
         self.out.push_str("<div class=\"em-from\">");
         self.linked(name, provider.url.as_deref());
         self.out.push_str("</div>");
      }
      if let Some(author) = embed
         .author
         .as_ref()
         .filter(|author| !author.name.is_empty())
      {
         self.out.push_str("<div class=\"em-author\">");
         if let Some(icon) = author
            .proxy_icon_url
            .as_deref()
            .or(author.icon_url.as_deref())
         {
            let src = self.src(icon, Kind::Image, file_name(icon));
            put!(self.out, "<img alt=\"\" loading=\"lazy\"{src}>");
         }
         self.linked(&author.name, author.url.as_deref());
         self.out.push_str("</div>");
      }
      if let Some(title) = embed.title.as_deref().filter(|title| !title.is_empty()) {
         self.out.push_str("<div class=\"em-title md\">");
         match embed
            .url
            .as_deref()
            .filter(|url| crate::markdown::safe_url(url))
         {
            Some(url) => {
               put!(
                  self.out,
                  "<a href=\"{}\" target=\"_blank\" rel=\"noreferrer\">",
                  Esc(url)
               );
               self.inline(title);
               self.out.push_str("</a>");
            },
            None => self.inline(title),
         }
         self.out.push_str("</div>");
      }
      // A video's description stays out of sight, as in Discord.
      let shows_text = embed.kind != "video" && embed.kind != "gifv";
      if let Some(text) = embed
         .description
         .as_deref()
         .filter(|text| !text.is_empty() && shows_text)
      {
         self.out.push_str("<div class=\"em-text md\">");
         self.markup(text);
         self.out.push_str("</div>");
      }
      self.fields(embed);
   }

   fn fields(&mut self, embed: &Embed) {
      if embed.fields.is_empty() {
         return;
      }
      self.out.push_str("<div class=\"em-fields\">");
      // Up to three inline fields share a row of twelve columns.
      let mut at = 0;
      while at < embed.fields.len() {
         let inline = embed.fields[at..]
            .iter()
            .take(3)
            .take_while(|field| field.inline)
            .count();
         let row = &embed.fields[at..at + inline.max(1)];
         let span = 12 / row.len();
         for (place, field) in row.iter().enumerate() {
            let from = place * span + 1;
            put!(
               self.out,
               "<div style=\"grid-column:{from}/{}\"><div class=\"em-name md\">",
               from + span
            );
            self.inline(&field.name);
            self.out.push_str("</div><div class=\"em-value md\">");
            self.markup(&field.value);
            self.out.push_str("</div></div>");
         }
         at += row.len();
      }
      self.out.push_str("</div>");
   }

   fn embed_foot(&mut self, embed: &Embed) {
      let time = embed.timestamp.as_deref().and_then(parse_iso);
      let footer = embed
         .footer
         .as_ref()
         .filter(|footer| !footer.text.is_empty());
      if footer.is_none() && time.is_none() {
         return;
      }
      self.out.push_str("<div class=\"em-foot\">");
      if let Some(footer) = footer
         && let Some(icon) = footer
            .proxy_icon_url
            .as_deref()
            .or(footer.icon_url.as_deref())
      {
         let src = self.src(icon, Kind::Image, file_name(icon));
         put!(self.out, "<img alt=\"\" loading=\"lazy\"{src}>");
      }
      self.out.push_str("<span>");
      if let Some(footer) = footer {
         put!(self.out, "{}", Esc(&footer.text));
         if time.is_some() {
            self.out.push_str("<i class=\"sep\">•</i>");
         }
      }
      if let Some(time) = time {
         put!(self.out, "{}", Esc(&self.look.clock.stamp(time)));
      }
      self.out.push_str("</span></div>");
   }

   fn linked(&mut self, text: &str, url: Option<&str>) {
      match url.filter(|url| crate::markdown::safe_url(url)) {
         Some(url) => {
            put!(
               self.out,
               "<a href=\"{}\" target=\"_blank\" rel=\"noreferrer\">{}</a>",
               Esc(url),
               Esc(text)
            )
         },
         None => put!(self.out, "<span>{}</span>", Esc(text)),
      }
   }

   /// A GIF from Tenor and the like is a silent video that plays by itself.
   fn gif(&mut self, embed: &Embed, video: &EmbedMedia) {
      let shape = embed.thumbnail.as_ref().unwrap_or(video);
      let wide = video.width.or(shape.width).unwrap_or(0.0);
      let high = video.height.or(shape.height).unwrap_or(0.0);
      let (width, height) = fit(wide, high, 400.0, 300.0);
      let url = video.proxy_url.as_deref().unwrap_or(&video.url);
      let src = self.src(url, Kind::Video, file_name(&video.url));
      let style = if width > 0 {
         format!(" style=\"width:{width}px;aspect-ratio:{width}/{height}\"")
      } else {
         String::new()
      };
      put!(
         self.out,
         "<div class=\"shot gif\"{style}><video autoplay loop muted playsinline \
          preload=\"metadata\"{src}></video></div>"
      );
   }

   fn embed_video(&mut self, embed: &Embed, video: &EmbedMedia, max_width: f64, max_height: f64) {
      // Files Discord passes through play here. Players of other sites need
      // those sites, so their picture leads there.
      if video.proxy_url.is_some() {
         return self.single(&Visual::of(video, None, false), max_width, max_height);
      }
      let shape = embed.thumbnail.as_ref().unwrap_or(video);
      let (width, height) = fit(
         video.width.or(shape.width).unwrap_or(400.0),
         video.height.or(shape.height).unwrap_or(225.0),
         max_width,
         max_height,
      );
      let (width, height) = (width.max(150), height.max(144));
      put!(
         self.out,
         "<div class=\"shot site\" style=\"width:{width}px;aspect-ratio:{width}/{height}\">"
      );
      if let Some(image) = &embed.thumbnail {
         let visual = Visual::of(image, None, false);
         let src = self.src(visual.url, Kind::Image, visual.name);
         put!(self.out, "<img alt=\"\" loading=\"lazy\"{src}>");
      }
      let url = embed.url.as_deref().unwrap_or(&video.url);
      if crate::markdown::safe_url(url) {
         put!(
            self.out,
            "<div class=\"site-play\"><a href=\"{0}\" target=\"_blank\" rel=\"noreferrer\" \
             aria-label=\"{1}\">{2}</a><a href=\"{0}\" target=\"_blank\" \
             rel=\"noreferrer\">{3}</a></div>",
            Esc(url),
            self.look.clock.lang.play(),
            Icon("play"),
            Icon("open")
         );
      }
      self.out.push_str("</div>");
   }
}

/// How large an embed's picture may be. Upright videos get more height.
fn limits(embed: &Embed) -> (f64, f64) {
   let provider = embed
      .provider
      .as_ref()
      .and_then(|provider| provider.name.as_deref());
   let upright = embed
      .video
      .as_ref()
      .is_some_and(|video| video.height > video.width);
   if provider == Some("TikTok") || (upright && provider == Some("YouTube")) {
      (400.0, 450.0)
   } else {
      (400.0, 300.0)
   }
}
