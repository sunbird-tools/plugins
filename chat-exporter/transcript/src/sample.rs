//! A made-up channel that holds every kind of message, for tests and for
//! looking at the design.

use std::collections::HashMap;

use serde::Deserialize;

use crate::{
   book::Book,
   model::{
      Channel,
      Guild,
      Invite,
      Member,
      Message,
      Role,
      User,
   },
};

#[derive(Deserialize)]
struct File {
   guild:           Guild,
   channel:         Channel,
   users:           Vec<User>,
   members:         HashMap<String, Member>,
   roles:           Vec<Role>,
   channels:        Vec<Channel>,
   invites:         HashMap<String, Invite>,
   me:              String,
   messages:        Vec<Message>,
   thread:          Channel,
   thread_messages: Vec<Message>,
   now:             i64,
}

pub struct Sample {
   pub book:            Book,
   pub messages:        Vec<Message>,
   pub thread:          Channel,
   pub thread_messages: Vec<Message>,
   pub now:             i64,
}

impl Sample {
   /// # Panics
   /// When the sample file doesn't fit the payloads, which a test would catch
   /// first.
   #[must_use]
   pub fn load() -> Self {
      Self::read(include_str!("../fixtures/showcase.json"))
         .expect("the sample reads like Discord's payloads")
   }

   /// # Errors
   /// When the text isn't shaped like the sample file.
   pub fn read(text: &str) -> serde_json::Result<Self> {
      let file: File = serde_json::from_str(text)?;
      let book = Book {
         guild:    Some(file.guild),
         channel:  file.channel,
         users:    file
            .users
            .into_iter()
            .map(|user| (user.id.clone(), user))
            .collect(),
         members:  file.members,
         roles:    file
            .roles
            .into_iter()
            .map(|role| (role.id.clone(), role))
            .collect(),
         channels: file
            .channels
            .into_iter()
            .map(|channel| (channel.id.clone(), channel))
            .collect(),
         guilds:   HashMap::new(),
         invites:  file.invites,
         me:       Some(file.me),
      };
      Ok(Self {
         book,
         messages: file.messages,
         thread: file.thread,
         thread_messages: file.thread_messages,
         now: file.now,
      })
   }
}
