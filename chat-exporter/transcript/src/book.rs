//! Who and what the ids in a channel stand for.

use std::collections::HashMap;

use crate::{
   lang::Lang,
   markdown::Names,
   model::{
      Channel,
      Guild,
      Invite,
      Member,
      Role,
      User,
      snowflake_ms,
   },
   time::Clock,
};

const CDN: &str = "https://cdn.discordapp.com";

/// Everything looked up by id while writing a transcript.
#[derive(Clone, Debug, Default)]
pub struct Book {
   pub guild:    Option<Guild>,
   pub channel:  Channel,
   pub users:    HashMap<String, User>,
   pub members:  HashMap<String, Member>,
   pub roles:    HashMap<String, Role>,
   pub channels: HashMap<String, Channel>,
   /// Other servers, for the origin of forwarded messages.
   pub guilds:   HashMap<String, Guild>,
   pub invites:  HashMap<String, Invite>,
   /// Whoever exports. Mentions of them are highlighted as in Discord.
   pub me:       Option<String>,
}

/// What a channel is, as far as its icon and name are concerned.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Place {
   Text,
   Voice,
   Stage,
   News,
   Forum,
   Thread,
   Direct,
   Group,
}

impl Place {
   /// What Discord writes before the name: nothing for a voice channel or a
   /// conversation.
   #[must_use]
   pub const fn hash(self) -> &'static str {
      match self {
         Self::Text | Self::News | Self::Forum => "#",
         Self::Voice | Self::Stage | Self::Thread | Self::Direct | Self::Group => "",
      }
   }
}

impl Channel {
   #[must_use]
   pub const fn place(&self) -> Place {
      match self.kind {
         1 => Place::Direct,
         2 => Place::Voice,
         3 => Place::Group,
         5 => Place::News,
         10..=12 => Place::Thread,
         13 => Place::Stage,
         15 | 16 => Place::Forum,
         _ => Place::Text,
      }
   }
}

impl Book {
   /// The name shown above a user's messages.
   #[must_use]
   pub fn name<'a>(&'a self, user: &'a User) -> &'a str {
      self
         .members
         .get(&user.id)
         .and_then(|member| member.nick.as_deref())
         .filter(|nick| !nick.is_empty())
         .unwrap_or_else(|| user.display())
   }

   /// A member's roles, the highest first.
   fn roles_of(&self, id: &str) -> Vec<&Role> {
      let Some(member) = self.members.get(id) else {
         return Vec::new();
      };
      let mut roles: Vec<_> = member
         .roles
         .iter()
         .filter_map(|role| self.roles.get(role))
         .collect();
      roles.sort_by(|a, b| b.position.cmp(&a.position).then_with(|| a.id.cmp(&b.id)));
      roles
   }

   /// The role that colours a member's name.
   #[must_use]
   pub fn colour_role(&self, id: &str) -> Option<&Role> {
      self
         .roles_of(id)
         .into_iter()
         .find(|role| role.primary() != 0)
   }

   /// The role whose icon stands behind a member's name.
   #[must_use]
   pub fn icon_role(&self, id: &str) -> Option<&Role> {
      self
         .roles_of(id)
         .into_iter()
         .find(|role| role.icon.is_some() || role.unicode_emoji.is_some())
   }

   #[must_use]
   pub fn avatar(&self, user: &User) -> String {
      if let (Some(guild), Some(hash)) = (
         self.guild.as_ref(),
         self
            .members
            .get(&user.id)
            .and_then(|member| member.avatar.as_ref()),
      ) {
         return format!(
            "{CDN}/guilds/{}/users/{}/avatars/{hash}.webp?size=80",
            guild.id, user.id
         );
      }
      if let Some(hash) = &user.avatar {
         return format!("{CDN}/avatars/{}/{hash}.webp?size=80", user.id);
      }
      let index = match user.discriminator.parse::<u64>() {
         Ok(number) if number > 0 => number % 5,
         _ => (user.id.parse::<u64>().unwrap_or(0) >> 22) % 6,
      };
      format!("{CDN}/embed/avatars/{index}.png")
   }

   #[must_use]
   pub fn decoration(&self, user: &User) -> Option<String> {
      self
         .members
         .get(&user.id)
         .and_then(|member| member.avatar_decoration_data.as_ref())
         .or(user.avatar_decoration_data.as_ref())
         .filter(|decoration| !decoration.asset.is_empty())
         .map(|d| {
            format!(
               "{CDN}/avatar-decoration-presets/{}.png?size=96&passthrough=false",
               d.asset
            )
         })
   }

   /// The font a user picked for their name.
   #[must_use]
   pub fn name_font(&self, user: &User) -> u32 {
      self
         .members
         .get(&user.id)
         .and_then(|member| member.display_name_styles.as_ref())
         .or(user.display_name_styles.as_ref())
         .map_or(0, |style| style.font_id)
   }

   /// The name of the exported place, as its header shows it.
   #[must_use]
   pub fn title(&self) -> String {
      self.channel_title(&self.channel)
   }

   #[must_use]
   pub fn channel_title(&self, channel: &Channel) -> String {
      if !channel.name.is_empty() {
         return channel.name.clone();
      }
      let names: Vec<_> = channel
         .recipients
         .iter()
         .map(|user| self.name(user))
         .collect();
      names.join(", ")
   }

   /// Finds a user by id among everyone the channel has seen.
   #[must_use]
   pub fn user(&self, id: &str) -> Option<&User> {
      self
         .users
         .get(id)
         .or_else(|| self.channel.recipients.iter().find(|user| user.id == id))
   }

   #[must_use]
   pub fn names<'a>(&'a self, clock: &'a Clock, now: i64) -> BookNames<'a> {
      BookNames {
         book: self,
         clock,
         now,
      }
   }

   /// Which of Discord's greetings a join message gets, picked by when it was
   /// sent.
   #[must_use]
   pub fn greeting(message: &str, lang: Lang) -> &'static str {
      const EN: [&str; 13] = [
         "{user} joined the party.",
         "{user} is here.",
         "Welcome, {user}. We hope you brought pizza.",
         "A wild {user} appeared.",
         "{user} just landed.",
         "{user} just slid into the server.",
         "{user} just showed up!",
         "Welcome {user}. Say hi!",
         "{user} hopped into the server.",
         "Everyone welcome {user}!",
         "Glad you're here, {user}.",
         "Good to see you, {user}.",
         "Yay you made it, {user}!",
      ];
      const DE: [&str; 13] = [
         "{user} ist der Gruppe beigetreten.",
         "{user} ist hier.",
         "Willkommen, {user}. Wir hoffen, du hast Pizza mitgebracht.",
         "Ein wildes {user} erscheint!",
         "{user} ist gelandet.",
         "{user} ist gerade auf den Server geschlittert.",
         "{user} ist gerade aufgetaucht!",
         "Willkommen, {user}! Sag hallo!",
         "{user} ist auf den Server gehüpft.",
         "Heißen wir {user} herzlich willkommen!",
         "Schön, dass du da bist, {user}.",
         "Schön, dich zu sehen, {user}.",
         "Juhu, du hast es geschafft, {user}!",
      ];
      let index = usize::try_from(snowflake_ms(message).rem_euclid(13)).unwrap_or(0);
      match lang {
         Lang::En => EN[index],
         Lang::De => DE[index],
      }
   }
}

impl Role {
   /// The role's main colour, or 0 for none.
   #[must_use]
   pub fn primary(&self) -> u32 {
      self
         .colors
         .as_ref()
         .map_or(self.color, |colors| colors.primary_color)
   }
}

/// Names for the mentions in one transcript.
pub struct BookNames<'a> {
   book:  &'a Book,
   clock: &'a Clock,
   now:   i64,
}

impl Names for BookNames<'_> {
   fn user(&self, id: &str) -> String {
      self.book.user(id).map_or_else(
         || self.clock.lang.unknown_user().to_owned(),
         |u| self.book.name(u).to_owned(),
      )
   }

   fn role(&self, id: &str) -> String {
      self.book.roles.get(id).map_or_else(
         || self.clock.lang.unknown_role().to_owned(),
         |role| role.name.clone(),
      )
   }

   fn channel(&self, id: &str) -> String {
      let channel = self
         .book
         .channels
         .get(id)
         .or((self.book.channel.id == id).then_some(&self.book.channel));
      channel.map_or_else(
         || self.clock.lang.unknown_channel().to_owned(),
         |channel| self.book.channel_title(channel),
      )
   }

   fn guide(&self, kind: &str) -> String {
      let lang = self.clock.lang;
      match kind {
         "customize" => lang.channels_roles(),
         "browse" => lang.browse_channels(),
         _ => lang.server_guide(),
      }
      .to_owned()
   }

   fn time(&self, secs: i64, style: char) -> String {
      self
         .clock
         .markup(secs.saturating_mul(1000), style, self.now)
   }
}
