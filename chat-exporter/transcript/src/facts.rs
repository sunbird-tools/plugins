//! Which chat a transcript holds: names and ids, as far as the chat has them.

use crate::{
   book::{
      Book,
      Place,
   },
   lang::Lang,
   model::{
      Channel,
      User,
   },
};

/// One line about a chat, such as its server's name.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Fact {
   pub label: &'static str,
   pub value: String,
   /// Whether the value is an id, made to be copied.
   pub id:    bool,
}

/// `@name`, or nothing for webhooks, which have no account.
#[must_use]
pub fn handle(user: &User) -> Option<String> {
   if user.username.is_empty() || user.is_webhook() {
      return None;
   }
   // Bots still carry the number that people lost.
   Some(match user.discriminator.as_str() {
      "" | "0" => format!("@{}", user.username),
      number => format!("@{}#{number}", user.username),
   })
}

/// What is known about `channel`. A direct message has no server, a channel has
/// no recipient.
#[must_use]
pub fn facts(channel: &Channel, book: &Book, lang: Lang) -> Vec<Fact> {
   let mut facts = Vec::new();
   let mut add = |label, value: &str, id| {
      if !value.is_empty() {
         facts.push(Fact {
            label,
            value: value.to_owned(),
            id,
         });
      }
   };
   if let Some(guild) = &book.guild {
      add(lang.fact_server(), &guild.name, false);
      add(lang.fact_server_id(), &guild.id, true);
   }
   let place = channel.place();
   let parent = channel.parent_id.as_ref().and_then(|id| {
      book
         .channels
         .get(id)
         .or_else(|| Some(&book.channel).filter(|channel| channel.id == *id))
   });
   match place {
      Place::Direct | Place::Group => {
         for user in &channel.recipients {
            let name = book.name(user);
            let shown =
               handle(user).map_or_else(|| name.to_owned(), |handle| format!("{name} ({handle})"));
            add(lang.fact_user(), &shown, false);
            add(lang.fact_user_id(), &user.id, true);
         }
      },
      Place::Thread => {
         if let Some(parent) = parent {
            add(
               lang.fact_channel(),
               &format!("{}{}", parent.place().hash(), parent.name),
               false,
            );
            add(lang.fact_channel_id(), &parent.id, true);
         }
         add(lang.fact_thread(), &channel.name, false);
         add(lang.fact_thread_id(), &channel.id, true);
         return facts;
      },
      _ => {
         if let Some(parent) = parent {
            add(lang.fact_category(), &parent.name, false);
         }
         add(
            lang.fact_channel(),
            &format!("{}{}", place.hash(), channel.name),
            false,
         );
      },
   }
   add(lang.fact_channel_id(), &channel.id, true);
   facts
}
