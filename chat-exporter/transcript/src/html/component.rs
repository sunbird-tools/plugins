//! Buttons, menus and the layouts bots build messages from.

use std::fmt::Write as _;

use super::{
   Esc,
   Icon,
   Kind,
   Page,
   media::{
      Visual,
      file_name,
      file_size,
   },
   put,
};
use crate::{
   markdown::safe_url,
   model::{
      Component,
      Message,
      flag,
   },
};

const DEPTH: u8 = 6;

impl Page<'_> {
   pub fn components(&mut self, message: &Message) {
      if message.components.is_empty() {
         return;
      }
      let v2 = message.has(flag::COMPONENTS_V2);
      put!(
         self.out,
         "<div class=\"parts{}\">",
         if v2 { " v2" } else { "" }
      );
      self.parts(&message.components, 0);
      self.out.push_str("</div>");
   }

   fn parts(&mut self, parts: &[Component], depth: u8) {
      if depth < DEPTH {
         for part in parts {
            self.component(part, depth + 1);
         }
      }
   }

   fn component(&mut self, part: &Component, depth: u8) {
      match part.kind {
         1 => {
            self.out.push_str("<div class=\"actions\">");
            self.parts(&part.components, depth);
            self.out.push_str("</div>");
         },
         2 => self.button(part),
         3 | 5..=8 => self.select(part),
         9 => {
            self.out.push_str("<div class=\"section\"><div>");
            self.parts(&part.components, depth);
            self.out.push_str("</div>");
            if let Some(accessory) = &part.accessory {
               self.component(accessory, depth);
            }
            self.out.push_str("</div>");
         },
         10 => {
            self.out.push_str("<div class=\"md text\">");
            self.markup(part.content.as_deref().unwrap_or_default());
            self.out.push_str("</div>");
         },
         11 => self.thumbnail(part),
         12 => {
            let visuals: Vec<_> = part
               .items
               .iter()
               .map(|item| Visual::of(&item.media, item.description.as_deref(), item.spoiler))
               .collect();
            self.out.push_str("<div class=\"gallery\">");
            self.mosaic(&visuals);
            self.out.push_str("</div>");
         },
         13 => self.component_file(part),
         14 => {
            let line = if part.divider == Some(false) {
               ""
            } else {
               " line"
            };
            let wide = if part.spacing == 2 { " wide" } else { "" };
            put!(self.out, "<div class=\"gap{line}{wide}\"></div>");
         },
         17 => self.container(part, depth),
         _ => self.parts(&part.components, depth),
      }
   }

   fn container(&mut self, part: &Component, depth: u8) {
      let style = Self::accent(part.accent_color, "--c");
      let accent = if part.accent_color.is_some() {
         " accent"
      } else {
         ""
      };
      if part.spoiler {
         self
            .out
            .push_str("<div class=\"cover box-cover hid\" role=\"button\" tabindex=\"0\">");
      }
      put!(self.out, "<div class=\"box{accent}\"{style}>");
      self.parts(&part.components, depth);
      self.out.push_str("</div>");
      if part.spoiler {
         self.warning();
         self.out.push_str("</div>");
      }
   }

   fn button(&mut self, part: &Component) {
      let style = match part.style {
         1 | 6 => "blue",
         3 => "green",
         4 => "red",
         _ => "grey",
      };
      let off = if part.disabled { " off" } else { "" };
      let url = part
         .url
         .as_deref()
         .filter(|url| part.style == 5 && safe_url(url));
      match url {
         Some(url) => {
            put!(
               self.out,
               "<a class=\"btn {style}{off}\" href=\"{}\" target=\"_blank\" rel=\"noreferrer\">",
               Esc(url)
            )
         },
         None => put!(self.out, "<span class=\"btn {style}{off}\">"),
      }
      if let Some(emoji) = &part.emoji {
         self.emoji(emoji);
      }
      if let Some(label) = part.label.as_deref().filter(|label| !label.is_empty()) {
         put!(self.out, "<span>{}</span>", Esc(label));
      }
      if url.is_some() {
         put!(self.out, "{}</a>", Icon("open"));
      } else {
         self.out.push_str("</span>");
      }
   }

   fn select(&mut self, part: &Component) {
      let off = if part.disabled { " off" } else { "" };
      put!(self.out, "<div class=\"select{off}\"><span>");
      let chosen: Vec<_> = part
         .options
         .iter()
         .filter(|option| option.default)
         .collect();
      if chosen.is_empty() {
         let hint = part.placeholder.as_deref().filter(|text| !text.is_empty());
         put!(
            self.out,
            "<em>{}</em>",
            Esc(hint.unwrap_or_else(|| self.look.clock.lang.choose()))
         );
      }
      for option in chosen {
         if let Some(emoji) = &option.emoji {
            self.emoji(emoji);
         }
         put!(self.out, "{} ", Esc(&option.label));
      }
      put!(self.out, "</span>{}</div>", Icon("down"));
   }

   fn thumbnail(&mut self, part: &Component) {
      let Some(media) = &part.media else { return };
      let visual = Visual::of(media, part.description.as_deref(), part.spoiler);
      let src = self.src(visual.url, Kind::Image, visual.name);
      let cover = if part.spoiler {
         " cover hid\" role=\"button\" tabindex=\"0"
      } else {
         ""
      };
      put!(
         self.out,
         "<div class=\"thumb{cover}\"><img data-zoom alt=\"{}\" loading=\"lazy\"{src}></div>",
         Esc(visual.alt)
      );
   }

   fn component_file(&mut self, part: &Component) {
      let Some(media) = &part.file else { return };
      let url = media.proxy_url.as_deref().unwrap_or(&media.url);
      let name = part
         .name
         .as_deref()
         .unwrap_or_else(|| file_name(&media.url));
      let href = self.href(url, Kind::File, name);
      put!(
         self.out,
         "<div class=\"file\"><svg class=\"file-icon\" aria-hidden=\"true\"><use \
          href=\"#f-unknown\"/></svg><div><a class=\"file-name\" \
          download{href}>{}</a><small>{}</small></div><a class=\"get\" title=\"{}\" \
          download{href}>{}</a></div>",
         Esc(name),
         file_size(part.size),
         self.look.clock.lang.download(),
         Icon("download"),
      );
   }
}
