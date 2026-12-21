//! One message: its frame, its author, and the parts in Discord's order.

use std::fmt::Write as _;

use super::{
   Esc,
   Icon,
   Kind,
   Page,
   markup::hex,
   moment,
   put,
};
use crate::{
   model::{
      Interaction,
      Message,
      User,
      flag,
   },
   time::parse_iso,
};

/// Discord's own small arrow, shown where the original's avatar would be.
const REPLY: &str =
   "<svg class=\"i\" viewBox=\"0 0 12 8\"><path d=\"M0.809739 3.59646L5.12565 0.468433C5.17446 \
    0.431163 5.23323 0.408043 5.2951 0.401763C5.35698 0.395482 5.41943 0.406298 5.4752 \
    0.432954C5.53096 0.45961 5.57776 0.50101 5.61013 0.552343C5.64251 0.603676 5.65914 0.662833 \
    5.6581 0.722939V2.3707C10.3624 2.3707 11.2539 5.52482 11.3991 7.21174C11.4028 7.27916 11.3848 \
    7.34603 11.3474 7.40312C11.3101 7.46021 11.2554 7.50471 11.1908 7.53049C11.1262 7.55626 \
    11.0549 7.56204 10.9868 7.54703C10.9187 7.53201 10.857 7.49695 10.8104 7.44666C8.72224 \
    5.08977 5.6581 5.63359 5.6581 5.63359V7.28135C5.65831 7.34051 5.64141 7.39856 5.60931 \
    7.44894C5.5772 7.49932 5.53117 7.54004 5.4764 7.5665C5.42163 7.59296 5.3603 7.60411 5.29932 \
    7.59869C5.23834 7.59328 5.18014 7.57151 5.13128 7.53585L0.809739 4.40892C0.744492 4.3616 \
    0.691538 4.30026 0.655067 4.22975C0.618596 4.15925 0.599609 4.08151 0.599609 4.00269C0.599609 \
    3.92386 0.618596 3.84612 0.655067 3.77562C0.691538 3.70511 0.744492 3.64377 0.809739 \
    3.59646Z\"/></svg>";
const VERIFIED_BOT: u64 = 1 << 16;

impl Page<'_> {
   pub fn message(&mut self, message: &Message, at: i64, first: bool) {
      // A thread opens with a copy of the message it was started from.
      if message.kind == 21
         && let Some(starter) = message.reply_to()
      {
         let mut starter = starter.clone();
         // The original keeps its own place in the parent channel.
         starter.id.clone_from(&message.id);
         // Its card would lead to where the reader already is.
         starter.thread = None;
         return self.message(
            &starter,
            moment(message.reply_to().unwrap_or(message)),
            true,
         );
      }
      let chat = message.is_chat();
      let reply = chat && (message.kind == 19 || command(message).is_some());
      self.out.push_str("<article class=\"msg");
      for (on, class) in [
         (first, " first"),
         (!chat, " sys"),
         (reply, " answers"),
         (message.thread.is_some(), " threads"),
         (self.pings_me(message), " pings"),
         (message.kind == 24, " automod"),
         (message.has(flag::EPHEMERAL), " private"),
      ] {
         if on {
            self.out.push_str(class);
         }
      }
      put!(self.out, "\" id=\"m{}\">", Esc(&message.id));
      if chat {
         self.chat(message, at, first);
      } else {
         self.system(message, at);
      }
      self.out.push_str("</article>\n");
   }

   fn pings_me(&self, message: &Message) -> bool {
      let Some(me) = &self.book.me else {
         return false;
      };
      message.mention_everyone
         || message.mentions.iter().any(|user| user.id == *me)
         || self.book.members.get(me).is_some_and(|member| {
            message
               .mention_roles
               .iter()
               .any(|role| member.roles.contains(role))
         })
   }

   fn chat(&mut self, message: &Message, at: i64, first: bool) {
      if message.kind == 19 {
         self.reply(message);
      } else if let Some(command) = command(message) {
         self.command(message, command);
      }
      if first {
         self.avatar(&message.author);
         self.out.push_str("<h3 class=\"head\">");
         self.name(&message.author, "span", "");
         self.badges(message);
         self.stamp(at, "ts", &self.look.clock.stamp(at));
         self.out.push_str("</h3>");
      } else {
         self.stamp(at, "ts alt", &self.look.clock.time(at));
      }
      if !message.content.is_empty() && !only_a_gif(message) {
         self.out.push_str("<div class=\"md\">");
         self.content(&message.content);
         self.edited(message);
         self.out.push_str("</div>");
      }
      self.accessories(message);
   }

   /// The small parts under the text.
   pub fn accessories(&mut self, message: &Message) {
      let from = self.out.len();
      self.out.push_str("<div class=\"acc\">");
      let empty = self.out.len();
      self.forward(message);
      if let Some(poll) = &message.poll {
         self.poll(poll);
      }
      self.invites(&message.content);
      self.attachments(&message.attachments);
      if !message.has(flag::SUPPRESS_EMBEDS) {
         self.embeds(&message.embeds);
      }
      self.stickers(&message.sticker_items);
      self.components(message);
      if message.content.is_empty() && message.is_chat() {
         self.edited(message);
      }
      self.reactions(&message.reactions);
      if let Some(thread) = &message.thread {
         self.thread_card(thread);
      }
      if self.out.len() == empty {
         self.out.truncate(from);
      } else {
         self.out.push_str("</div>");
      }
   }

   pub fn stamp(&mut self, at: i64, class: &str, shown: &str) {
      let clock = &self.look.clock;
      put!(
         self.out,
         "<time class=\"{class}\" datetime=\"{}\" title=\"{}\">{}</time>",
         crate::time::iso(at),
         Esc(&clock.full(at)),
         Esc(shown)
      );
   }

   fn edited(&mut self, message: &Message) {
      let Some(at) = message.edited_timestamp.as_deref().and_then(parse_iso) else {
         return;
      };
      let clock = &self.look.clock;
      put!(
         self.out,
         " <span class=\"edited\" title=\"{}\">{}</span>",
         Esc(&clock.full(at)),
         clock.lang.edited()
      );
   }

   fn avatar(&mut self, user: &User) {
      let whose = self.whose(user);
      let src = self.src(&self.book.avatar(user), Kind::Avatar, "");
      put!(
         self.out,
         "<img class=\"av\" alt=\"\" loading=\"lazy\"{whose}{src}>"
      );
      if let Some(url) = self.book.decoration(user) {
         let src = self.src(&url, Kind::Avatar, "");
         put!(
            self.out,
            "<img class=\"deco\" alt=\"\" loading=\"lazy\"{src}>"
         );
      }
   }

   /// Everything between a name and the time.
   fn badges(&mut self, message: &Message) {
      let user = &message.author;
      let book = self.book;
      self.clan(user);
      if let Some(role) = book.icon_role(&user.id) {
         let name = Esc(&role.name);
         if let Some(hash) = &role.icon {
            let url = format!(
               "https://cdn.discordapp.com/role-icons/{}/{hash}.webp?size=40",
               role.id
            );
            let src = self.src(&url, Kind::Emoji, "");
            put!(
               self.out,
               "<img class=\"role-icon\" alt=\"{name}\" title=\"{name}\"{src}>"
            );
         } else if let Some(emoji) = &role.unicode_emoji {
            let src = self.src(&super::markup::emoji_url(emoji), Kind::Emoji, "");
            put!(
               self.out,
               "<img class=\"role-icon\" alt=\"{name}\" title=\"{name}\"{src}>"
            );
         }
      }
      self.tag(message);
   }

   pub fn clan(&mut self, user: &User) {
      let Some(clan) = &user.primary_guild else {
         return;
      };
      if clan.identity_enabled == Some(false) {
         return;
      }
      let Some(tag) = clan.tag.as_deref().filter(|tag| !tag.is_empty()) else {
         return;
      };
      self.out.push_str("<span class=\"clan\">");
      if let (Some(guild), Some(badge)) = (&clan.identity_guild_id, &clan.badge) {
         let url = format!("https://cdn.discordapp.com/clan-badges/{guild}/{badge}.png?size=16");
         let src = self.src(&url, Kind::Emoji, "");
         put!(self.out, "<img alt=\"\"{src}>");
      }
      put!(self.out, "{}</span>", Esc(tag));
   }

   /// APP, OFFICIAL, SERVER, or the mark of whoever opened a forum post.
   pub fn tag(&mut self, message: &Message) {
      let user = &message.author;
      let lang = self.look.clock.lang;
      let text = if user.system || message.author.id == "643945264868098049" {
         lang.official()
      } else if message.has(flag::IS_CROSSPOST) {
         lang.server()
      } else if user.bot || message.webhook_id.is_some() {
         lang.app()
      } else {
         ""
      };
      if !text.is_empty() {
         let check = user.public_flags & VERIFIED_BOT != 0 || user.system;
         self.out.push_str("<span class=\"tag\">");
         if check {
            put!(self.out, "{}", Icon("check"));
         }
         put!(self.out, "{text}</span>");
      }
      if self.starter.is_some_and(|id| id == user.id) {
         put!(
            self.out,
            "<span class=\"tag op\" title=\"{}\">OP</span>",
            lang.original_poster()
         );
      }
   }

   fn mini_avatar(&mut self, user: &User) {
      let whose = self.whose(user);
      let src = self.src(&self.book.avatar(user), Kind::Avatar, "");
      put!(
         self.out,
         "<img class=\"mini\" alt=\"\" loading=\"lazy\"{whose}{src}>"
      );
   }

   /// The line above a reply.
   fn reply(&mut self, message: &Message) {
      let lang = self.look.clock.lang;
      self.out.push_str("<div class=\"re\">");
      let Some(original) = message.reply_to() else {
         put!(
            self.out,
            "<span class=\"mini gone\">{}</span><em>{}</em></div>",
            REPLY,
            lang.reply_deleted()
         );
         return;
      };
      self.mini_avatar(&original.author);
      self.tag(original);
      let pinged = message
         .mentions
         .iter()
         .any(|user| user.id == original.author.id);
      self.name(&original.author, "span", if pinged { "@" } else { "" });
      self.clan(&original.author);
      put!(
         self.out,
         "<a class=\"said\" href=\"#m{}\">",
         Esc(&original.id)
      );
      self.summary(original);
      self.out.push_str("</a></div>");
   }

   /// A message in one line.
   pub fn summary(&mut self, message: &Message) {
      let lang = self.look.clock.lang;
      let voice = message.has(flag::VOICE);
      let hint = if voice {
         lang.reply_voice()
      } else if !message.sticker_items.is_empty() {
         lang.reply_sticker()
      } else if !message.attachments.is_empty() || !message.embeds.is_empty() {
         lang.reply_attachment()
      } else if command(message).is_some() {
         lang.reply_command()
      } else {
         lang.reply_message()
      };
      let icon = if voice {
         Some("mic")
      } else if !message.sticker_items.is_empty() {
         Some("sticker")
      } else if !message.attachments.is_empty() || !message.embeds.is_empty() {
         Some("image")
      } else {
         None
      };
      if let Some(poll) = &message.poll {
         put!(
            self.out,
            "<span class=\"line\">{}</span>",
            Esc(poll.question.text.as_deref().unwrap_or_default())
         );
         put!(self.out, "{}", Icon("poll"));
         return;
      }
      if !message.is_chat() {
         let text = self.system_text(message);
         put!(self.out, "<span class=\"line\">{}</span>", Esc(&text));
         return;
      }
      if message.content.is_empty() {
         put!(self.out, "<em class=\"line\">{hint}</em>");
      } else {
         self.out.push_str("<span class=\"line\">");
         self.preview(&message.content);
         self.edited(message);
         self.out.push_str("</span>");
      }
      if let Some(icon) = icon {
         put!(self.out, "{}", Icon(icon));
      }
   }

   /// `Name used /command`, above a bot's answer.
   fn command(&mut self, message: &Message, command: &Interaction) {
      let lang = self.look.clock.lang;
      self.out.push_str("<div class=\"re\">");
      self.mini_avatar(&command.user);
      self.name(&command.user, "span", "");
      let name = command.name.as_deref().or_else(|| {
         message
            .interaction
            .as_ref()
            .and_then(|interaction| interaction.name.as_deref())
      });
      if let Some(name) = name {
         let (before, after) = lang
            .used()
            .split_once("{command}")
            .unwrap_or((lang.used(), ""));
         put!(
            self.out,
            "{before}<span class=\"cmd\">{}{}</span>{after}",
            Icon("apps"),
            Esc(name)
         );
      }
      if let Some(target) = &command.target_user {
         self.out.push_str("<i class=\"sep\">∙</i>");
         self.mini_avatar(target);
         self.name(target, "span", "");
      }
      self.out.push_str("</div>");
   }

   /// A forwarded message, behind its bar.
   fn forward(&mut self, message: &Message) {
      let lang = self.look.clock.lang;
      for snapshot in &message.message_snapshots {
         let inner = &snapshot.message;
         put!(
            self.out,
            "<div class=\"fwd\"><div class=\"fwd-in\"><div class=\"fwd-head\">{}{}</div>",
            Icon("forward"),
            lang.forwarded()
         );
         if !inner.content.is_empty() && !only_a_gif(inner) {
            self.out.push_str("<div class=\"md\">");
            self.content(&inner.content);
            self.edited(inner);
            self.out.push_str("</div>");
         }
         self.accessories(inner);
         self.origin(message, inner);
         self.out.push_str("</div></div>");
      }
   }

   fn origin(&mut self, message: &Message, inner: &Message) {
      let Some(from) = &message.message_reference else {
         return;
      };
      let book = self.book;
      let channel = from.channel_id.as_deref().and_then(|id| {
         (book.channel.id == id)
            .then_some(&book.channel)
            .or_else(|| book.channels.get(id))
      });
      let own = book
         .guild
         .as_ref()
         .is_some_and(|own| from.guild_id.as_ref() == Some(&own.id));
      let guild = from
         .guild_id
         .as_deref()
         .filter(|_| !own)
         .and_then(|id| book.guilds.get(id));
      let at = moment(inner);
      let when = self.look.clock.date(at);
      self.out.push_str("<div class=\"fwd-foot\">");
      let name = match (guild, channel) {
         (Some(guild), _) => {
            if let Some(hash) = &guild.icon {
               let url = format!(
                  "https://cdn.discordapp.com/icons/{}/{hash}.webp?size=32",
                  guild.id
               );
               let src = self.src(&url, Kind::Avatar, "");
               put!(self.out, "<img alt=\"\"{src}>");
            }
            Some(guild.name.clone())
         },
         (None, Some(channel)) if own => Some(format!("#{}", book.channel_title(channel))),
         _ => None,
      };
      if let Some(name) = name {
         put!(self.out, "{}<i class=\"sep\">•</i>", Esc(&name));
      }
      self.stamp(at, "", &when);
      self.out.push_str("</div>");
   }

   /// A colour for the accent of a card.
   pub fn accent(colour: Option<u32>, property: &str) -> String {
      colour.map_or_else(String::new, |colour| {
         format!(" style=\"{property}:{}\"", hex(colour))
      })
   }
}

/// The command a message answers.
fn command(message: &Message) -> Option<&Interaction> {
   let found = message
      .interaction
      .as_ref()
      .or(message.interaction_metadata.as_ref())?;
   // Kind 2 is a command. Buttons and forms don't get a line.
   (found.kind == 2 && !found.user.id.is_empty()).then_some(found)
}

/// A message that is only a link to a GIF or picture shows the picture without
/// the link.
fn only_a_gif(message: &Message) -> bool {
   let [embed] = message.embeds.as_slice() else {
      return false;
   };
   matches!(embed.kind.as_str(), "image" | "gifv")
      && !message.has(flag::SUPPRESS_EMBEDS)
      && embed.url.as_deref() == Some(message.content.trim())
}
