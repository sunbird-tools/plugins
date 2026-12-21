//! The list of posts a forum shows in place of messages.

use std::fmt::Write as _;

use super::{
   Esc,
   Html,
   Icon,
   Kind,
   Media,
   Page,
   moment,
   put,
};
use crate::{
   book::Book,
   model::{
      Attachment,
      Channel,
      Message,
      snowflake_ms,
   },
};

/// One post in a forum.
#[derive(Clone, Debug, Default)]
pub struct Post {
   pub thread: Channel,
   /// The message that opened it, when it still exists.
   pub first:  Option<Message>,
}

impl Html {
   /// The posts of a forum, in the order given. Each leads to its thread's
   /// panel.
   #[must_use]
   pub fn posts(&mut self, posts: &[Post], book: &Book, media: &dyn Media) -> String {
      let mut page = self.batch(book, media);
      page.out.push_str("<div class=\"posts\">\n");
      for post in posts {
         page.post(post);
      }
      page.out.push_str("</div>\n");
      page.out
   }
}

impl Page<'_> {
   fn post(&mut self, post: &Post) {
      let lang = self.look.clock.lang;
      let thread = &post.thread;
      put!(
         self.out,
         "<a class=\"post\" href=\"#t{}\"><div class=\"post-in\">",
         Esc(&thread.id)
      );
      let tags: Vec<_> = thread
         .applied_tags
         .iter()
         .filter_map(|id| {
            self
               .book
               .channel
               .available_tags
               .iter()
               .find(|tag| tag.id == *id)
         })
         .collect();
      if !tags.is_empty() {
         self.out.push_str("<div class=\"ptags\">");
         for tag in tags {
            self.out.push_str("<span class=\"ptag\">");
            match (&tag.emoji_id, &tag.emoji_name) {
               (Some(id), name) => {
                  self.custom_emoji(id, name.as_deref().unwrap_or(&tag.name), false);
               },
               (None, Some(emoji)) => self.unicode_emoji(emoji),
               (None, None) => {},
            }
            put!(self.out, "{}</span>", Esc(&tag.name));
         }
         self.out.push_str("</div>");
      }
      put!(
         self.out,
         "<h3>{}</h3><div class=\"post-said\">",
         Esc(&thread.name)
      );
      if let Some(first) = &post.first {
         self.name(&first.author, "b", "");
         self.out.push_str("<span>: </span>");
         self.summary(first);
      } else {
         put!(self.out, "<em class=\"line\">{}</em>", lang.reply_deleted());
      }
      self.out.push_str("</div><div class=\"post-foot\">");
      if let Some(first) = &post.first {
         self.reactions(&first.reactions[..first.reactions.len().min(1)]);
      }
      let at = post
         .first
         .as_ref()
         .map_or_else(|| snowflake_ms(&thread.id), moment);
      put!(
         self.out,
         "<span class=\"post-count\">{}{}</span><i>•</i>",
         Icon("chat"),
         lang.grouped(thread.total_message_sent.max(thread.message_count))
      );
      self.stamp(at, "", &self.look.clock.date(at));
      self.out.push_str("</div></div>");
      let picture = post
         .first
         .as_ref()
         .and_then(|first| first.attachments.iter().find(|file| shown(file)));
      if let Some(picture) = picture {
         let src = self.src(&picture.url, Kind::Image, &picture.filename);
         put!(
            self.out,
            "<img class=\"post-pic\" alt=\"\" loading=\"lazy\"{src}>"
         );
      }
      self.out.push_str("</a>\n");
   }
}

/// Whether a file works as a post's small picture. Spoilers stay hidden.
fn shown(file: &Attachment) -> bool {
   const SPOILER: u64 = 1 << 3;
   file
      .content_type
      .as_deref()
      .is_some_and(|kind| kind.starts_with("image/"))
      && !file.filename.starts_with("SPOILER_")
      && file.flags & SPOILER == 0
}
