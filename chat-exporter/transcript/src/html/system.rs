//! System messages: joins, pins, calls, boosts and the like.

use std::fmt::Write as _;

use super::{
   Esc,
   Icon,
   Kind,
   Page,
   put,
};
use crate::{
   book::{
      Book,
      Place,
   },
   lang::Lang,
   model::{
      Message,
      User,
   },
   time::parse_iso,
};

/// A value in a system message's sentence.
enum Part<'a> {
   User(&'a User),
   /// Emphasised, as Discord draws links in these lines.
   Strong(String),
   Plain(String),
   /// A jump within the page: where to, and the words.
   Link(String, String),
}

type Parts<'a> = Vec<(&'static str, Part<'a>)>;

impl Page<'_> {
   pub fn system(&mut self, message: &Message, at: i64) {
      // AutoMod draws a chat message, and poll results draw a card.
      if message.kind == 24 {
         return self.automod(message, at);
      }
      let (icon, colour) = icon(message, self.book.me.as_deref());
      put!(
         self.out,
         "<div class=\"sys-line\"><span class=\"sys-icon {colour}\">{}</span><div>",
         Icon(icon)
      );
      let (sentence, parts) = sentence(message, self.book, self.look.clock.lang);
      self.fill(&sentence, &parts);
      self.stamp(at, "ts", &self.look.clock.stamp(at));
      self.out.push_str("</div></div>");
      if message.kind == 46 {
         self.poll_result(message);
      } else {
         self.accessories(message);
      }
   }

   /// The same sentence without any markup.
   pub fn system_text(&self, message: &Message) -> String {
      system_text(message, self.book, self.look.clock.lang)
   }

   fn fill(&mut self, sentence: &str, parts: &Parts<'_>) {
      let mut rest = sentence;
      while let Some((before, after)) = rest.split_once('{') {
         put!(self.out, "{}", Esc(before));
         let Some((key, after)) = after.split_once('}') else {
            break;
         };
         match parts.iter().find(|(name, _)| *name == key) {
            Some((_, Part::User(user))) => self.name(user, "b", ""),
            Some((_, Part::Strong(text))) => put!(self.out, "<b>{}</b>", Esc(text)),
            Some((_, Part::Plain(text))) => put!(self.out, "{}", Esc(text)),
            Some((_, Part::Link(to, text))) => {
               put!(self.out, "<a href=\"#{}\">{}</a>", Esc(to), Esc(text));
            },
            None => {},
         }
         rest = after;
      }
      put!(self.out, "{}", Esc(rest));
   }

   /// AutoMod's report: whose message it stopped, where, and by which rule.
   fn automod(&mut self, message: &Message, at: i64) {
      let lang = self.look.clock.lang;
      let embed = message.embeds.first();
      let field = |name: &str| {
         let fields = embed
            .map(|embed| embed.fields.as_slice())
            .unwrap_or_default();
         fields
            .iter()
            .find(|field| field.name == name)
            .map(|field| field.value.as_str())
      };
      put!(
         self.out,
         "<span class=\"av automod-av\">{}</span><h3 class=\"head\"><span \
          class=\"name\">AutoMod</span><span class=\"tag\">{}{}</span>",
         Icon("shield"),
         Icon("check"),
         lang.system()
      );
      self.stamp(at, "ts", &self.look.clock.stamp(at));
      self.out.push_str("</h3><div class=\"md\">");
      let channel = field("channel_id")
         .unwrap_or(&message.channel_id)
         .to_owned();
      let (before, after) = lang
         .blocked()
         .split_once("{channel}")
         .unwrap_or((lang.blocked(), ""));
      put!(self.out, "{before}");
      self.markup(&format!("<#{channel}>"));
      put!(
         self.out,
         "{after}</div><div class=\"acc\"><div class=\"caught\">"
      );
      let src = self.src(&self.book.avatar(&message.author), Kind::Avatar, "");
      put!(
         self.out,
         "<img class=\"av\" alt=\"\" loading=\"lazy\"{src}><div class=\"head\">"
      );
      self.name(&message.author, "span", "");
      self.stamp(at, "ts", &self.look.clock.stamp(at));
      self.out.push_str("</div><div class=\"md\">");
      if let Some(text) = embed.and_then(|embed| embed.description.as_deref()) {
         self.markup(text);
      }
      self.out.push_str("</div><p>");
      if let Some(keyword) = field("keyword") {
         put!(
            self.out,
            "{}: {}<i class=\"sep\">•</i>",
            lang.keyword(),
            Esc(keyword)
         );
      }
      put!(
         self.out,
         "{}: {}</p></div></div>",
         lang.rule(),
         Esc(field("rule_name").unwrap_or_default())
      );
   }
}

/// A system message in one plain sentence.
#[must_use]
pub fn system_text(message: &Message, book: &Book, lang: Lang) -> String {
   let (sentence, parts) = sentence(message, book, lang);
   let mut out = String::new();
   let mut rest = sentence.as_str();
   while let Some((before, after)) = rest.split_once('{') {
      out.push_str(before);
      let Some((key, after)) = after.split_once('}') else {
         break;
      };
      match parts.iter().find(|(name, _)| *name == key) {
         Some((_, Part::User(user))) => out.push_str(book.name(user)),
         Some((_, Part::Strong(text) | Part::Plain(text) | Part::Link(_, text))) => {
            out.push_str(text)
         },
         None => {},
      }
      rest = after;
   }
   out + rest
}

/// The icon beside a system message and its colour class.
fn icon(message: &Message, me: Option<&str>) -> (&'static str, &'static str) {
   match message.kind {
      1 | 7 => ("join", "green"),
      2 => ("leave", "red"),
      3 if missed(message, me) => ("missed-call", ""),
      3 => ("call", "green"),
      4 => ("pencil", ""),
      5 => ("refresh", ""),
      6 => ("pin", ""),
      8..=11 => ("boost", "pink"),
      18 | 21 => ("thread", ""),
      27 | 28 | 29 | 31 => ("stage", if message.kind == 28 { "" } else { "green" }),
      30 => ("speaker", "green"),
      36..=39 => {
         (
            "shield",
            if message.kind == 36 || message.kind == 38 {
               "red"
            } else {
               "green"
            },
         )
      },
      44 => ("shop", "green"),
      46 => ("poll", ""),
      _ => ("join", "green"),
   }
}

/// Whether the reader wasn't part of a call that has ended.
fn missed(message: &Message, me: Option<&str>) -> bool {
   let (Some(call), Some(me)) = (&message.call, me) else {
      return false;
   };
   call.ended_timestamp.is_some()
      && message.author.id != me
      && !call.participants.iter().any(|id| id == me)
}

/// How long something took, in Discord's loose words.
fn span(ms: i64, lang: Lang) -> String {
   let minutes = (ms / 60_000).max(0);
   let (en, de) = match minutes {
      _ if ms < 45_000 => ("a few seconds".to_owned(), "ein paar Sekunden".to_owned()),
      0..=1 => ("a minute".to_owned(), "eine Minute".to_owned()),
      2..=44 => (format!("{minutes} minutes"), format!("{minutes} Minuten")),
      45..=89 => ("an hour".to_owned(), "eine Stunde".to_owned()),
      90..=1_319 => {
         let hours = (minutes + 30) / 60;
         (format!("{hours} hours"), format!("{hours} Stunden"))
      },
      1_320..=2_159 => ("a day".to_owned(), "einen Tag".to_owned()),
      _ => {
         let days = (minutes + 720) / 1_440;
         (format!("{days} days"), format!("{days} Tage"))
      },
   };
   match lang {
      Lang::En => en,
      Lang::De => de,
   }
}

#[allow(clippy::too_many_lines, reason = "one arm for each kind of message")]
fn sentence<'a>(message: &'a Message, book: &'a Book, lang: Lang) -> (String, Parts<'a>) {
   use Part::{
      Link,
      Plain,
      Strong,
      User,
   };
   let pick = |en: &'static str, de: &'static str| if lang == Lang::De { de } else { en };
   let user = ("user", User(&message.author));
   let content = || message.content.clone();
   let guild = || {
      Strong(
         book
            .guild
            .as_ref()
            .map(|guild| guild.name.clone())
            .unwrap_or_default(),
      )
   };
   let other = || message.mentions.first();
   let post = || {
      let parent = book
         .channel
         .parent_id
         .as_ref()
         .and_then(|id| book.channels.get(id));
      parent.is_some_and(|parent| parent.place() == Place::Forum)
   };
   let field = |name: &str| {
      let fields = message
         .embeds
         .first()
         .map(|embed| embed.fields.as_slice())
         .unwrap_or_default();
      fields
         .iter()
         .find(|field| field.name == name)
         .map(|field| field.value.clone())
   };
   let boost = |tier: u8| {
      let text = pick(
         "{user} just boosted the server! {guild} has achieved {tier}",
         "{user} hat den Server gerade geboostet! {guild} hat {tier} erreicht!",
      );
      let tier = pick("Level {n}!", "Level {n}").replace("{n}", &tier.to_string());
      (text, vec![
         ("user", User(&message.author)),
         ("guild", guild()),
         ("tier", Strong(tier)),
      ])
   };
   let (text, parts): (&str, Parts<'a>) = match message.kind {
      1 | 2 => {
         let Some(target) = other() else {
            return (content(), Vec::new());
         };
         let alone = target.id == message.author.id;
         let text = match (message.kind, alone, book.channel.place() == Place::Thread) {
            (1, _, true) => {
               pick(
                  "{user} added {other} to the thread.",
                  "{user} hat {other} zum Thread hinzugefügt.",
               )
            },
            (1, ..) => {
               pick(
                  "{user} added {other} to the group.",
                  "{user} hat {other} zur Gruppe hinzugefügt.",
               )
            },
            (_, true, false) => pick("{user} left the group.", "{user} hat die Gruppe verlassen."),
            (_, _, true) => {
               pick(
                  "{user} removed {other} from the thread.",
                  "{user} hat {other} aus dem Thread entfernt.",
               )
            },
            _ => {
               pick(
                  "{user} removed {other} from the group.",
                  "{user} hat {other} aus der Gruppe entfernt.",
               )
            },
         };
         (text, vec![user, ("other", User(target))])
      },
      3 => {
         let end = message
            .call
            .as_ref()
            .and_then(|call| parse_iso(call.ended_timestamp.as_deref()?));
         let long = end.map(|end| span(end - super::moment(message), lang));
         let text = match (missed(message, book.me.as_deref()), long.is_some()) {
            (true, true) => {
               pick(
                  "You missed a call from {user} that lasted {long}.",
                  "Du hast einen Anruf von {user} verpasst, der {long} gedauert hat.",
               )
            },
            (true, false) => {
               pick(
                  "You missed a call from {user}.",
                  "Du hast einen Anruf von {user} verpasst.",
               )
            },
            (false, true) => {
               pick(
                  "{user} started a call that lasted {long}.",
                  "{user} hat einen Anruf gestartet, der {long} gedauert hat.",
               )
            },
            (false, false) => {
               pick(
                  "{user} started a call.",
                  "{user} hat einen Anruf gestartet.",
               )
            },
         };
         (text, vec![user, ("long", Plain(long.unwrap_or_default()))])
      },
      4 => {
         let text = if book.channel.place() == Place::Group {
            pick(
               "{user} changed the group name: {name}.",
               "{user} hat den Gruppennamen geändert: {name}.",
            )
         } else if post() {
            pick(
               "{user} changed the post title: {name}",
               "{user} hat den Post-Titel zu {name} geändert",
            )
         } else {
            pick(
               "{user} changed the channel name: {name}",
               "{user} hat den Kanalnamen zu: {name} geändert.",
            )
         };
         (text, vec![user, ("name", Strong(content()))])
      },
      5 => {
         (
            pick(
               "{user} changed the group icon.",
               "{user} hat das Gruppen-Icon geändert.",
            ),
            vec![user],
         )
      },
      6 => {
         let text = pick(
            "{user} pinned {message} to this channel. See all {pins}.",
            "{user} hat {message} an diesen Kanal angepinnt. Alle {pins} anzeigen.",
         );
         let target = message
            .message_reference
            .as_ref()
            .and_then(|from| from.message_id.clone());
         let word = pick("a message", "eine Nachricht").to_owned();
         let word = match target {
            Some(id) => Link(format!("m{id}"), word),
            None => Strong(word),
         };
         let pins = pick("pinned messages", "angepinnten Nachrichten").to_owned();
         (text, vec![user, ("message", word), ("pins", Strong(pins))])
      },
      7 => (Book::greeting(&message.id, lang), vec![user]),
      8 if message.content.parse::<u32>().is_ok_and(|times| times > 1) => {
         let text = pick(
            "{user} just boosted the server {times} times!",
            "{user} hat den Server gerade {times}-mal geboostet!",
         );
         (text, vec![user, ("times", Strong(content()))])
      },
      8 => {
         (
            pick(
               "{user} just boosted the server!",
               "{user} hat den Server gerade geboostet!",
            ),
            vec![user],
         )
      },
      9 => boost(1),
      10 => boost(2),
      11 => boost(3),
      12 => {
         let text = pick(
            "{user} has added {name} to this channel. Its most important updates will show up \
             here.",
            "{user} hat diesem Kanal {name} hinzugefügt. Die wichtigsten Updates werden hier \
             angezeigt.",
         );
         (text, vec![user, ("name", Strong(content()))])
      },
      14 => {
         let text = pick(
            "This server has been removed from Server Discovery because it no longer passes all \
             the requirements.",
            "Dieser Server wurde aus der Server-Entdeckung entfernt, da er nicht mehr alle \
             Anforderungen erfüllt.",
         );
         (text, Vec::new())
      },
      15 => {
         let text = pick(
            "This server is eligible for Server Discovery again and has been automatically \
             relisted!",
            "Dieser Server erfüllt wieder die Anforderungen der Server-Entdeckung und wurde \
             automatisch wieder aufgenommen!",
         );
         (text, Vec::new())
      },
      16 | 17 => {
         let text = pick(
            "This server has failed Discovery activity requirements.",
            "Dieser Server erfüllt die Aktivitätsanforderungen der Server-Entdeckung nicht.",
         );
         (text, Vec::new())
      },
      18 => {
         let text = pick(
            "{user} started a thread: {name}. See all {threads}.",
            "{user} hat einen Thread begonnen: {name}. Alle {threads} anzeigen.",
         );
         let id = message
            .message_reference
            .as_ref()
            .and_then(|from| from.channel_id.clone());
         let id = message
            .thread
            .as_ref()
            .map(|thread| thread.id.clone())
            .or(id)
            .unwrap_or_default();
         let threads = pick("threads", "Threads").to_owned();
         (text, vec![
            user,
            ("name", Link(format!("t{id}"), content())),
            ("threads", Strong(threads)),
         ])
      },
      22 => {
         let text = pick(
            "Wondering who to invite?",
            "Du fragst dich, wen du einladen sollst?",
         );
         (text, Vec::new())
      },
      25 => {
         let data = message.role_subscription_data.as_ref();
         let tier = data.map(|data| data.tier_name.clone()).unwrap_or_default();
         let months = data
            .map_or(1, |data| data.total_months_subscribed.max(1))
            .to_string();
         let text = if data.is_some_and(|data| data.is_renewal) {
            pick(
               "{user} renewed {tier} and has been a subscriber of {guild} for {months} months!",
               "{user} hat {tier} verlängert und ist seit {months} Monaten Abonnent von {guild}!",
            )
         } else {
            pick(
               "{user} joined {tier} and has been a subscriber of {guild} for {months} months!",
               "{user} ist {tier} beigetreten und ist seit {months} Monaten Abonnent von {guild}!",
            )
         };
         let parts = vec![
            user,
            ("tier", Strong(tier)),
            ("guild", guild()),
            ("months", Plain(months)),
         ];
         (text, parts)
      },
      27 => {
         (
            pick("{user} started {topic}", "{user} hat {topic} gestartet"),
            vec![user, ("topic", Strong(content()))],
         )
      },
      28 => {
         (
            pick("{user} ended {topic}", "{user} hat {topic} beendet"),
            vec![user, ("topic", Strong(content()))],
         )
      },
      29 => {
         (
            pick("{user} is now a speaker.", "{user} ist jetzt ein Sprecher."),
            vec![user],
         )
      },
      30 => {
         (
            pick(
               "{user} requested to speak.",
               "{user} hat eine Redeanfrage gesendet.",
            ),
            vec![user],
         )
      },
      31 => {
         (
            pick(
               "{user} changed the Stage topic: {topic}",
               "{user} hat das Stage-Thema zu {topic} geändert",
            ),
            vec![user, ("topic", Strong(content()))],
         )
      },
      32 => {
         let app = message
            .application
            .as_ref()
            .map(|app| app.name.clone())
            .unwrap_or_default();
         let text = pick(
            "{user} has added {app} to the server.",
            "{user} hat {app} zum Server hinzugefügt.",
         );
         (text, vec![user, ("app", Strong(app))])
      },
      36 => {
         let text = pick(
            "{user} enabled security actions for {guild}.",
            "{user} hat Sicherheitsmaßnahmen für {guild} aktiviert.",
         );
         (text, vec![user, ("guild", guild())])
      },
      37 => {
         let text = pick(
            "{user} disabled security actions for {guild}",
            "{user} hat Sicherheitsmaßnahmen für {guild} deaktiviert.",
         );
         (text, vec![user, ("guild", guild())])
      },
      38 => {
         (
            pick(
               "{user} reported a raid in {guild}.",
               "{user} hat einen Raid in {guild} gemeldet.",
            ),
            vec![user, ("guild", guild())],
         )
      },
      39 => {
         (
            pick(
               "{user} resolved an Activity Alert",
               "{user} hat eine Aktivitätswarnung behoben",
            ),
            vec![user],
         )
      },
      44 => {
         let product = message.purchase_notification.as_ref();
         let product = product.and_then(|bought| bought.guild_product_purchase.as_ref());
         let name = product
            .map(|product| product.product_name.clone())
            .unwrap_or_default();
         let text = pick(
            "{user} has purchased {product}!",
            "{user} hat {product} gekauft!",
         );
         (text, vec![user, ("product", Strong(name))])
      },
      46 => {
         let title = field("poll_question_text").unwrap_or_default();
         let text = pick(
            "{user}'s poll {title} has closed.",
            "Die Umfrage {title} von {user} wurde geschlossen.",
         );
         (text, vec![user, ("title", Strong(title))])
      },
      _ => return (lang.unsupported().to_owned(), Vec::new()),
   };
   (text.to_owned(), parts)
}
