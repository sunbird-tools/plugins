//! Names, roles and colours, from what the client already knows.

use std::collections::{
   HashMap,
   HashSet,
};

use serde_json::Value;
use transcript::{
   book::Book,
   model::{
      Channel,
      Guild,
      Member,
      Message,
      Role,
      User,
   },
};

use crate::{
   discord::{
      self,
      Fail,
   },
   sunbird::plugin::{
      host::current_user,
      stores::{
         Cell,
         sql,
      },
   },
};

/// Rows of text from the client's cache. A cache that changed its shape only
/// costs names.
async fn rows(query: &str, args: Vec<String>) -> Vec<Vec<String>> {
   let Ok(found) = sql(query.to_owned(), args).await else {
      return Vec::new();
   };
   let text = |cell| {
      match cell {
         Cell::Text(text) => text,
         Cell::Blob(bytes) => String::from_utf8(bytes).unwrap_or_default(),
         Cell::Integer(number) => number.to_string(),
         Cell::Real(_) | Cell::Null => String::new(),
      }
   };
   found
      .rows
      .into_iter()
      .map(|row| row.into_iter().map(text).collect())
      .collect()
}

async fn object(query: &str, id: &str) -> Option<Value> {
   let row = rows(query, vec![key(id)])
      .await
      .into_iter()
      .next()?
      .into_iter()
      .next()?;
   serde_json::from_str(&row).ok()
}

/// Ids are kept with leading zeros.
fn key(id: &str) -> String {
   format!("{id:0>20}")
}

fn read<T: serde::de::DeserializeOwned + Default>(value: &Value) -> T {
   serde_json::from_value(value.clone()).unwrap_or_default()
}

/// A channel and its server, as Discord's own objects for the JSON format.
#[derive(Default)]
pub struct Raw {
   pub guild:   Value,
   pub channel: Value,
}

/// Looks up a channel and everything its messages may name.
pub async fn book(channel: u64) -> Result<(Book, Raw), Fail> {
   let raw_channel = discord::value(&format!("/channels/{channel}")).await?;
   let channel: Channel = read(&raw_channel);
   let mut book = Book {
      me: current_user().map(|id| id.to_string()),
      ..Book::default()
   };
   let mut raw = Raw {
      guild:   Value::Null,
      channel: raw_channel,
   };
   book.users.extend(
      channel
         .recipients
         .iter()
         .map(|user| (user.id.clone(), user.clone())),
   );
   if let Some(id) = channel.guild_id.clone() {
      let cached = object("SELECT CAST(v AS TEXT) FROM guilds WHERE k = ?", &id).await;
      let guild = match cached {
         Some(guild) if guild["roles"].is_array() => guild,
         _ => {
            discord::value(&format!("/guilds/{id}"))
               .await
               .unwrap_or_default()
         },
      };
      // The cache keeps a server's own fields one level down.
      let properties = if guild["properties"].is_object() {
         &guild["properties"]
      } else {
         &guild
      };
      let mut own: Guild = read(properties);
      own.id.clone_from(&id);
      raw.guild = serde_json::json!({ "id": id, "name": own.name, "icon": own.icon });
      let roles = guild["roles"]
         .as_array()
         .map(Vec::as_slice)
         .unwrap_or_default();
      book.roles = roles
         .iter()
         .map(read::<Role>)
         .map(|role| (role.id.clone(), role))
         .collect();
      book.guild = Some(own);
      let query = "SELECT CAST(v AS TEXT) FROM channels WHERE json_extract(CAST(v AS TEXT), \
                   '$.guild_id') = ?";
      for row in rows(query, vec![id]).await {
         let Some(found) = row
            .first()
            .and_then(|row| serde_json::from_str::<Channel>(row).ok())
         else {
            continue;
         };
         book.channels.insert(found.id.clone(), found);
      }
   }
   // A thread's place in a forum decides how its first message looks.
   if let Some(parent) = channel
      .parent_id
      .as_ref()
      .filter(|id| !book.channels.contains_key(*id))
      && let Ok(found) = discord::value(&format!("/channels/{parent}")).await
   {
      book.channels.insert(parent.clone(), read(&found));
   }
   book.channel = channel;
   Ok((book, raw))
}

/// Everyone a batch of messages names.
fn people(messages: &[Message]) -> Vec<&User> {
   let mut found = Vec::new();
   for message in messages {
      found.push(&message.author);
      found.extend(&message.mentions);
      found.extend(message.interaction.iter().map(|one| &one.user));
      found.extend(message.interaction_metadata.iter().map(|one| &one.user));
      if let Some(original) = message.reply_to() {
         found.push(&original.author);
         found.extend(&original.mentions);
      }
      for snapshot in &message.message_snapshots {
         found.extend(&snapshot.message.mentions);
      }
   }
   found.retain(|user| !user.id.is_empty());
   found
}

/// Who was looked up already, so nobody is asked about twice.
#[derive(Default)]
pub struct Known {
   members: HashSet<String>,
   guilds:  HashSet<String>,
}

impl Known {
   /// Adds the people and servers in a batch of messages to the book.
   pub async fn learn(&mut self, messages: &[Message], book: &mut Book) {
      let mut new = Vec::new();
      for user in people(messages) {
         if !book.users.contains_key(&user.id) {
            book.users.insert(user.id.clone(), user.clone());
         }
         if self.members.insert(user.id.clone()) {
            new.push(user.id.clone());
         }
      }
      for message in messages {
         for channel in &message.mention_channels {
            book
               .channels
               .entry(channel.id.clone())
               .or_insert_with(|| channel.clone());
         }
      }
      if let Some(guild) = book.guild.as_ref().map(|guild| guild.id.clone()) {
         let found = members(&guild, &new).await;
         book.members.extend(found);
      }
      for message in messages {
         let Some(id) = message
            .message_reference
            .as_ref()
            .and_then(|from| from.guild_id.clone())
         else {
            continue;
         };
         if message.message_snapshots.is_empty() || !self.guilds.insert(id.clone()) {
            continue;
         }
         if let Some(guild) = object("SELECT CAST(v AS TEXT) FROM guilds WHERE k = ?", &id).await {
            let mut found: Guild = read(&guild["properties"]);
            found.id.clone_from(&id);
            book.guilds.insert(id, found);
         }
      }
   }
}

async fn members(guild: &str, ids: &[String]) -> HashMap<String, Member> {
   let mut found = HashMap::new();
   for ids in ids.chunks(200) {
      let marks = vec!["?"; ids.len()].join(",");
      let query = format!("SELECT k, CAST(v AS TEXT) FROM members WHERE k IN ({marks})");
      let keys = ids
         .iter()
         .map(|id| format!("{}:{}", key(guild), key(id)))
         .collect();
      for row in rows(&query, keys).await {
         let [at, member] = row.as_slice() else {
            continue;
         };
         let Some((_, user)) = at.split_once(':') else {
            continue;
         };
         if let Ok(member) = serde_json::from_str(member) {
            found.insert(user.trim_start_matches('0').to_owned(), member);
         }
      }
   }
   found
}
