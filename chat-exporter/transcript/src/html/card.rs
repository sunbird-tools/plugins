//! Reactions, polls, thread cards and invites.

use std::fmt::Write as _;

use super::{
   Esc,
   Icon,
   Kind,
   Page,
   moment,
   put,
};
use crate::{
   model::{
      Channel,
      Message,
      Poll,
      Reaction,
   },
   time::parse_iso,
};

impl Page<'_> {
   pub fn reactions(&mut self, reactions: &[Reaction]) {
      if reactions.is_empty() {
         return;
      }
      self.out.push_str("<div class=\"reacts\">");
      for reaction in reactions {
         let super_only = reaction.burst_count > 0 && reaction.burst_count >= reaction.count;
         let mine = if reaction.me || reaction.me_burst {
            " mine"
         } else {
            ""
         };
         let glow = reaction
            .burst_colors
            .first()
            .filter(|colour| super_only && is_hex(colour))
            .map_or_else(String::new, |colour| format!(" style=\"--c:{colour}\""));
         let burst = if glow.is_empty() { "" } else { " burst" };
         put!(self.out, "<span class=\"react{mine}{burst}\"{glow}>");
         self.emoji(&reaction.emoji);
         put!(
            self.out,
            "<b>{}</b></span>",
            reaction.count.max(reaction.burst_count).max(1)
         );
      }
      self.out.push_str("</div>");
   }

   pub fn poll(&mut self, poll: &Poll) {
      let lang = self.look.clock.lang;
      let counts = poll
         .results
         .as_ref()
         .map(|r| r.answer_counts.as_slice())
         .unwrap_or_default();
      let total: u64 = counts.iter().map(|count| count.count).sum();
      let most = counts.iter().map(|count| count.count).max().unwrap_or(0);
      let ended = poll
         .results
         .as_ref()
         .is_some_and(|results| results.is_finalized)
         || poll
            .expiry
            .as_deref()
            .and_then(parse_iso)
            .is_some_and(|end| end <= self.look.now);
      self
         .out
         .push_str("<div class=\"poll\"><div class=\"poll-q\">");
      put!(
         self.out,
         "{}</div>",
         Esc(poll.question.text.as_deref().unwrap_or_default())
      );
      let hint = if poll.allow_multiselect {
         lang.poll_many()
      } else {
         lang.poll_one()
      };
      if !ended {
         put!(self.out, "<div class=\"poll-hint\">{hint}</div>");
      }
      self.out.push_str("<div class=\"options\">");
      for answer in &poll.answers {
         let count = counts.iter().find(|count| count.id == answer.answer_id);
         let votes = count.map_or(0, |count| count.count);
         let mine = count.is_some_and(|count| count.me_voted);
         let percent = if total > 0 {
            (votes * 200 + total) / (total * 2)
         } else {
            0
         };
         let class = match (ended && votes == most && votes > 0, mine) {
            (true, _) => " won",
            (false, true) => " mine",
            _ => "",
         };
         put!(
            self.out,
            "<div class=\"answer{class}\"><i class=\"fill\" style=\"width:{percent}%\"></i>"
         );
         if let Some(emoji) = &answer.poll_media.emoji {
            self.emoji(emoji);
         }
         put!(
            self.out,
            "<span class=\"label\">{}</span><span class=\"votes\">{}</span><b>{percent}%</b>",
            Esc(answer.poll_media.text.as_deref().unwrap_or_default()),
            lang.votes(votes)
         );
         if mine || !class.is_empty() {
            put!(self.out, "<span class=\"tick\">{}</span>", Icon("check"));
         }
         self.out.push_str("</div>");
      }
      put!(
         self.out,
         "</div><div class=\"poll-foot\">{}",
         lang.votes(total)
      );
      let end = poll.expiry.as_deref().and_then(parse_iso);
      if ended {
         put!(self.out, "<i class=\"sep\">∙</i>{}", lang.poll_closed());
      } else if let Some(end) = end {
         put!(
            self.out,
            "<i class=\"sep\">∙</i>{}",
            Esc(&self.look.clock.stamp(end))
         );
      }
      self.out.push_str("</div></div>");
   }

   /// The card under "poll has closed".
   pub fn poll_result(&mut self, message: &Message) {
      let Some(embed) = message
         .embeds
         .iter()
         .find(|embed| embed.kind == "poll_result")
      else {
         return;
      };
      let field = |name: &str| {
         embed
            .fields
            .iter()
            .find(|field| field.name == name)
            .map(|field| field.value.as_str())
      };
      let lang = self.look.clock.lang;
      let number = |name: &str| {
         field(name)
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0)
      };
      let (votes, total) = (number("victor_answer_votes"), number("total_votes"));
      self
         .out
         .push_str("<div class=\"acc\"><div class=\"result\"><div>");
      let winner = field("victor_answer_text");
      if let Some(emoji) = field("victor_answer_emoji_name") {
         let emoji = crate::model::Emoji {
            id:       field("victor_answer_emoji_id").map(ToOwned::to_owned),
            name:     Some(emoji.to_owned()),
            animated: field("victor_answer_emoji_animated") == Some("true"),
         };
         self.emoji(&emoji);
      }
      let headline = winner.unwrap_or_else(|| {
         if total == 0 {
            lang.no_votes()
         } else {
            lang.tie()
         }
      });
      put!(self.out, "<div><b>{}", Esc(headline));
      if winner.is_some() {
         put!(self.out, "<span class=\"tick\">{}</span>", Icon("check"));
      }
      self.out.push_str("</b><small>");
      if winner.is_some() && total > 0 {
         let percent = (votes * 200 + total) / (total * 2);
         put!(
            self.out,
            "{}<i class=\"sep\">•</i>{percent}%",
            lang.winner()
         );
      }
      self.out.push_str("</small></div></div>");
      let poll = message
         .message_reference
         .as_ref()
         .and_then(|from| from.message_id.as_deref());
      if let Some(poll) = poll {
         put!(
            self.out,
            "<a class=\"btn grey\" href=\"#m{}\">{}</a>",
            Esc(poll),
            lang.view_poll()
         );
      }
      self.out.push_str("</div></div>");
   }

   /// The card that leads to a thread.
   pub fn thread_card(&mut self, thread: &Channel) {
      let lang = self.look.clock.lang;
      let count = thread.total_message_sent.max(thread.message_count);
      put!(
         self.out,
         "<a class=\"thread\" href=\"#t{}\"><div><b>{}</b><span class=\"cta\">{}</span></div><div \
          class=\"last\">",
         Esc(&thread.id),
         Esc(&thread.name),
         lang.thread_count(count)
      );
      match self.media.last_message(&thread.id) {
         Some(last) => {
            let src = self.src(&self.book.avatar(&last.author), Kind::Avatar, "");
            put!(
               self.out,
               "<img class=\"mini\" alt=\"\" loading=\"lazy\"{src}>"
            );
            self.name(&last.author, "span", "");
            self.out.push_str("<span class=\"said\">");
            self.summary(last);
            self.out.push_str("</span>");
            let at = moment(last);
            self.stamp(at, "", &self.look.clock.date(at));
         },
         None => put!(self.out, "<em>{}</em>", lang.thread_empty()),
      }
      self.out.push_str("</div></a>");
   }

   /// Cards for the server invites in a message.
   pub fn invites(&mut self, text: &str) {
      let book = self.book;
      let lang = self.look.clock.lang;
      for code in invite_codes(text) {
         let Some(invite) = book.invites.get(code) else {
            continue;
         };
         let Some(guild) = &invite.guild else { continue };
         put!(self.out, "<div class=\"invite\"><div class=\"invite-in\">");
         if let Some(hash) = &guild.icon {
            let url = format!(
               "https://cdn.discordapp.com/icons/{}/{hash}.webp?size=96",
               guild.id
            );
            let src = self.src(&url, Kind::Avatar, "");
            put!(
               self.out,
               "<img class=\"guild\" alt=\"\" loading=\"lazy\"{src}>"
            );
         } else {
            put!(
               self.out,
               "<span class=\"guild\">{}</span>",
               Esc(&acronym(&guild.name))
            );
         }
         put!(self.out, "<div><b>{}</b><small>", Esc(&guild.name));
         if invite.approximate_member_count > 0 {
            put!(
               self.out,
               "<i class=\"on\"></i>{}<i class=\"off\"></i>{}",
               lang.online(invite.approximate_presence_count),
               lang.members(invite.approximate_member_count)
            );
         }
         put!(
            self.out,
            "</small></div></div><a class=\"btn green\" href=\"https://discord.gg/{}\" \
             target=\"_blank\" rel=\"noreferrer\"><span>{}</span></a></div>",
            Esc(code),
            lang.join()
         );
      }
   }
}

/// The codes of the invite links in a text, each once.
#[must_use]
pub fn invite_codes(text: &str) -> Vec<&str> {
   let mut codes = Vec::new();
   for host in [
      "discord.gg/",
      "discord.com/invite/",
      "discordapp.com/invite/",
   ] {
      for (at, _) in text.match_indices(host) {
         let rest = &text[at + host.len()..];
         let len = rest
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-')
            .count();
         if (2..=64).contains(&len) && !codes.contains(&&rest[..len]) {
            codes.push(&rest[..len]);
         }
      }
   }
   codes
}

/// The letters Discord draws for a server without an icon.
fn acronym(name: &str) -> String {
   name
      .split_whitespace()
      .filter_map(|word| word.chars().next())
      .take(3)
      .collect()
}

fn is_hex(colour: &str) -> bool {
   colour
      .strip_prefix('#')
      .is_some_and(|rest| rest.len() == 6 && rest.bytes().all(|b| b.is_ascii_hexdigit()))
}
