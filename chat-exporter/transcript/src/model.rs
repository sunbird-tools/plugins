//! Discord's payloads, as far as a transcript needs them.
//!
//! Every field is optional in practice: Discord adds message kinds faster than
//! anyone documents them, and one odd message must never stop an export.

use serde::{
   Deserialize,
   Deserializer,
};
use serde_json::Value;

/// Reads `null` like a missing field.
fn lenient<'de, D, T>(de: D) -> Result<T, D::Error>
where
   D: Deserializer<'de>,
   T: Default + for<'a> Deserialize<'a>,
{
   let value = Value::deserialize(de)?;
   Ok(serde_json::from_value(value).unwrap_or_default())
}

/// Reads a list and leaves out the entries that don't fit.
fn each<'de, D, T>(de: D) -> Result<Vec<T>, D::Error>
where
   D: Deserializer<'de>,
   T: for<'a> Deserialize<'a>,
{
   let Value::Array(items) = Value::deserialize(de)? else {
      return Ok(Vec::new());
   };
   Ok(items
      .into_iter()
      .filter_map(|item| serde_json::from_value(item).ok())
      .collect())
}

/// Reads an id or number that may arrive as a string or a number.
fn text<'de, D: Deserializer<'de>>(de: D) -> Result<String, D::Error> {
   Ok(match Value::deserialize(de)? {
      Value::String(text) => text,
      Value::Number(number) => number.to_string(),
      _ => String::new(),
   })
}

macro_rules! payload {
   ($($(#[$doc:meta])* $name:ident { $($(#[$attr:meta])* $field:ident: $ty:ty),* $(,)? })*) => {$(
      $(#[$doc])*
      #[derive(Clone, Debug, Default, Deserialize)]
      #[serde(default)]
      pub struct $name { $($(#[$attr])* pub $field: $ty),* }
   )*};
}

payload! {
    /// A message as `GET /channels/{id}/messages` returns it.
    Message {
        #[serde(deserialize_with = "text")] id: String,
        #[serde(deserialize_with = "text")] channel_id: String,
        #[serde(rename = "type", deserialize_with = "lenient")] kind: u16,
        #[serde(deserialize_with = "lenient")] content: String,
        #[serde(deserialize_with = "lenient")] author: User,
        #[serde(deserialize_with = "lenient")] timestamp: String,
        #[serde(deserialize_with = "lenient")] edited_timestamp: Option<String>,
        #[serde(deserialize_with = "lenient")] flags: u64,
        #[serde(deserialize_with = "lenient")] pinned: bool,
        #[serde(deserialize_with = "lenient")] mention_everyone: bool,
        #[serde(deserialize_with = "each")] mentions: Vec<User>,
        #[serde(deserialize_with = "each")] mention_roles: Vec<String>,
        #[serde(deserialize_with = "each")] mention_channels: Vec<Channel>,
        #[serde(deserialize_with = "each")] attachments: Vec<Attachment>,
        #[serde(deserialize_with = "each")] embeds: Vec<Embed>,
        #[serde(deserialize_with = "each")] reactions: Vec<Reaction>,
        #[serde(deserialize_with = "each")] sticker_items: Vec<Sticker>,
        #[serde(deserialize_with = "each")] components: Vec<Component>,
        #[serde(deserialize_with = "lenient")] webhook_id: Option<String>,
        #[serde(deserialize_with = "lenient")] application_id: Option<String>,
        #[serde(deserialize_with = "lenient")] application: Option<Application>,
        #[serde(deserialize_with = "lenient")] message_reference: Option<Reference>,
        #[serde(deserialize_with = "lenient")] referenced_message: Option<Box<Message>>,
        #[serde(deserialize_with = "each")] message_snapshots: Vec<Snapshot>,
        #[serde(deserialize_with = "lenient")] interaction: Option<Interaction>,
        #[serde(deserialize_with = "lenient")] interaction_metadata: Option<Interaction>,
        #[serde(deserialize_with = "lenient")] thread: Option<Channel>,
        #[serde(deserialize_with = "lenient")] call: Option<Call>,
        #[serde(deserialize_with = "lenient")] poll: Option<Poll>,
        #[serde(deserialize_with = "lenient")] role_subscription_data: Option<RoleSubscription>,
        #[serde(deserialize_with = "lenient")] purchase_notification: Option<Purchase>,
    }

    User {
        #[serde(deserialize_with = "text")] id: String,
        #[serde(deserialize_with = "lenient")] username: String,
        #[serde(deserialize_with = "text")] discriminator: String,
        #[serde(deserialize_with = "lenient")] global_name: Option<String>,
        #[serde(deserialize_with = "lenient")] avatar: Option<String>,
        #[serde(deserialize_with = "lenient")] bot: bool,
        #[serde(deserialize_with = "lenient")] system: bool,
        #[serde(deserialize_with = "lenient")] public_flags: u64,
        #[serde(deserialize_with = "lenient")] avatar_decoration_data: Option<Decoration>,
        #[serde(deserialize_with = "lenient")] primary_guild: Option<ClanTag>,
        #[serde(deserialize_with = "lenient")] display_name_styles: Option<NameStyle>,
        #[serde(deserialize_with = "lenient")] locale: Option<String>,
    }

    Decoration { #[serde(deserialize_with = "lenient")] asset: String }

    NameStyle { #[serde(deserialize_with = "lenient")] font_id: u32 }

    ClanTag {
        #[serde(deserialize_with = "lenient")] identity_guild_id: Option<String>,
        #[serde(deserialize_with = "lenient")] identity_enabled: Option<bool>,
        #[serde(deserialize_with = "lenient")] tag: Option<String>,
        #[serde(deserialize_with = "lenient")] badge: Option<String>,
    }

    Member {
        #[serde(deserialize_with = "lenient")] nick: Option<String>,
        #[serde(deserialize_with = "lenient")] avatar: Option<String>,
        #[serde(deserialize_with = "each")] roles: Vec<String>,
        #[serde(deserialize_with = "lenient")] avatar_decoration_data: Option<Decoration>,
        #[serde(deserialize_with = "lenient")] display_name_styles: Option<NameStyle>,
    }

    Role {
        #[serde(deserialize_with = "text")] id: String,
        #[serde(deserialize_with = "lenient")] name: String,
        #[serde(deserialize_with = "lenient")] color: u32,
        #[serde(deserialize_with = "lenient")] colors: Option<RoleColors>,
        #[serde(deserialize_with = "lenient")] position: i64,
        #[serde(deserialize_with = "lenient")] icon: Option<String>,
        #[serde(deserialize_with = "lenient")] unicode_emoji: Option<String>,
    }

    RoleColors {
        #[serde(deserialize_with = "lenient")] primary_color: u32,
        #[serde(deserialize_with = "lenient")] secondary_color: Option<u32>,
        #[serde(deserialize_with = "lenient")] tertiary_color: Option<u32>,
    }

    Guild {
        #[serde(deserialize_with = "text")] id: String,
        #[serde(deserialize_with = "lenient")] name: String,
        #[serde(deserialize_with = "lenient")] icon: Option<String>,
        #[serde(deserialize_with = "lenient")] owner_id: Option<String>,
    }

    Channel {
        #[serde(deserialize_with = "text")] id: String,
        #[serde(rename = "type", deserialize_with = "lenient")] kind: u8,
        #[serde(deserialize_with = "lenient")] name: String,
        #[serde(deserialize_with = "lenient")] topic: Option<String>,
        #[serde(deserialize_with = "lenient")] guild_id: Option<String>,
        #[serde(deserialize_with = "lenient")] parent_id: Option<String>,
        #[serde(deserialize_with = "lenient")] owner_id: Option<String>,
        #[serde(deserialize_with = "lenient")] icon: Option<String>,
        #[serde(deserialize_with = "each")] recipients: Vec<User>,
        #[serde(deserialize_with = "lenient")] message_count: u64,
        #[serde(deserialize_with = "lenient")] total_message_sent: u64,
        #[serde(deserialize_with = "each")] applied_tags: Vec<String>,
        #[serde(deserialize_with = "each")] available_tags: Vec<ForumTag>,
        #[serde(deserialize_with = "lenient")] thread_metadata: Option<ThreadMetadata>,
    }

    /// What `GET /invites/{code}?with_counts=true` returns.
    Invite {
        #[serde(deserialize_with = "lenient")] code: String,
        #[serde(deserialize_with = "lenient")] guild: Option<Guild>,
        #[serde(deserialize_with = "lenient")] channel: Option<Channel>,
        #[serde(deserialize_with = "lenient")] approximate_member_count: u64,
        #[serde(deserialize_with = "lenient")] approximate_presence_count: u64,
    }

    ForumTag {
        #[serde(deserialize_with = "text")] id: String,
        #[serde(deserialize_with = "lenient")] name: String,
        #[serde(deserialize_with = "lenient")] emoji_id: Option<String>,
        #[serde(deserialize_with = "lenient")] emoji_name: Option<String>,
    }

    ThreadMetadata {
        #[serde(deserialize_with = "lenient")] archived: bool,
        #[serde(deserialize_with = "lenient")] locked: bool,
        #[serde(deserialize_with = "lenient")] create_timestamp: Option<String>,
    }

    Attachment {
        #[serde(deserialize_with = "text")] id: String,
        #[serde(deserialize_with = "lenient")] filename: String,
        #[serde(deserialize_with = "lenient")] title: Option<String>,
        #[serde(deserialize_with = "lenient")] description: Option<String>,
        #[serde(deserialize_with = "lenient")] content_type: Option<String>,
        #[serde(deserialize_with = "lenient")] size: u64,
        #[serde(deserialize_with = "lenient")] url: String,
        #[serde(deserialize_with = "lenient")] proxy_url: String,
        #[serde(deserialize_with = "lenient")] width: Option<f64>,
        #[serde(deserialize_with = "lenient")] height: Option<f64>,
        #[serde(deserialize_with = "lenient")] duration_secs: Option<f64>,
        #[serde(deserialize_with = "lenient")] waveform: Option<String>,
        #[serde(deserialize_with = "lenient")] flags: u64,
    }

    Embed {
        #[serde(rename = "type", deserialize_with = "lenient")] kind: String,
        #[serde(deserialize_with = "lenient")] title: Option<String>,
        #[serde(deserialize_with = "lenient")] description: Option<String>,
        #[serde(deserialize_with = "lenient")] url: Option<String>,
        #[serde(deserialize_with = "lenient")] timestamp: Option<String>,
        #[serde(deserialize_with = "lenient")] color: Option<u32>,
        #[serde(deserialize_with = "lenient")] footer: Option<EmbedFooter>,
        #[serde(deserialize_with = "lenient")] image: Option<EmbedMedia>,
        #[serde(deserialize_with = "lenient")] thumbnail: Option<EmbedMedia>,
        #[serde(deserialize_with = "lenient")] video: Option<EmbedMedia>,
        #[serde(deserialize_with = "lenient")] provider: Option<EmbedProvider>,
        #[serde(deserialize_with = "lenient")] author: Option<EmbedAuthor>,
        #[serde(deserialize_with = "each")] fields: Vec<EmbedField>,
    }

    EmbedFooter {
        #[serde(deserialize_with = "lenient")] text: String,
        #[serde(deserialize_with = "lenient")] icon_url: Option<String>,
        #[serde(deserialize_with = "lenient")] proxy_icon_url: Option<String>,
    }

    EmbedMedia {
        #[serde(deserialize_with = "lenient")] url: String,
        #[serde(deserialize_with = "lenient")] proxy_url: Option<String>,
        #[serde(deserialize_with = "lenient")] content_type: Option<String>,
        #[serde(deserialize_with = "lenient")] description: Option<String>,
        #[serde(deserialize_with = "lenient")] width: Option<f64>,
        #[serde(deserialize_with = "lenient")] height: Option<f64>,
    }

    EmbedProvider {
        #[serde(deserialize_with = "lenient")] name: Option<String>,
        #[serde(deserialize_with = "lenient")] url: Option<String>,
    }

    EmbedAuthor {
        #[serde(deserialize_with = "lenient")] name: String,
        #[serde(deserialize_with = "lenient")] url: Option<String>,
        #[serde(deserialize_with = "lenient")] icon_url: Option<String>,
        #[serde(deserialize_with = "lenient")] proxy_icon_url: Option<String>,
    }

    EmbedField {
        #[serde(deserialize_with = "lenient")] name: String,
        #[serde(deserialize_with = "lenient")] value: String,
        #[serde(deserialize_with = "lenient")] inline: bool,
    }

    Reaction {
        #[serde(deserialize_with = "lenient")] emoji: Emoji,
        #[serde(deserialize_with = "lenient")] count: u64,
        #[serde(deserialize_with = "lenient")] me: bool,
        #[serde(deserialize_with = "lenient")] me_burst: bool,
        #[serde(deserialize_with = "lenient")] burst_count: u64,
        #[serde(deserialize_with = "each")] burst_colors: Vec<String>,
    }

    Emoji {
        #[serde(deserialize_with = "lenient")] id: Option<String>,
        #[serde(deserialize_with = "lenient")] name: Option<String>,
        #[serde(deserialize_with = "lenient")] animated: bool,
    }

    Sticker {
        #[serde(deserialize_with = "text")] id: String,
        #[serde(deserialize_with = "lenient")] name: String,
        #[serde(deserialize_with = "lenient")] format_type: u8,
    }

    Application {
        #[serde(deserialize_with = "text")] id: String,
        #[serde(deserialize_with = "lenient")] name: String,
        #[serde(deserialize_with = "lenient")] icon: Option<String>,
    }

    Reference {
        #[serde(rename = "type", deserialize_with = "lenient")] kind: u8,
        #[serde(deserialize_with = "lenient")] message_id: Option<String>,
        #[serde(deserialize_with = "lenient")] channel_id: Option<String>,
        #[serde(deserialize_with = "lenient")] guild_id: Option<String>,
    }

    Snapshot { #[serde(deserialize_with = "lenient")] message: Message }

    Interaction {
        #[serde(deserialize_with = "text")] id: String,
        #[serde(rename = "type", deserialize_with = "lenient")] kind: u8,
        #[serde(deserialize_with = "lenient")] name: Option<String>,
        #[serde(deserialize_with = "lenient")] user: User,
        #[serde(deserialize_with = "lenient")] target_user: Option<User>,
    }

    Call {
        #[serde(deserialize_with = "each")] participants: Vec<String>,
        #[serde(deserialize_with = "lenient")] ended_timestamp: Option<String>,
    }

    Poll {
        #[serde(deserialize_with = "lenient")] question: PollMedia,
        #[serde(deserialize_with = "each")] answers: Vec<PollAnswer>,
        #[serde(deserialize_with = "lenient")] expiry: Option<String>,
        #[serde(deserialize_with = "lenient")] allow_multiselect: bool,
        #[serde(deserialize_with = "lenient")] results: Option<PollResults>,
    }

    PollMedia {
        #[serde(deserialize_with = "lenient")] text: Option<String>,
        #[serde(deserialize_with = "lenient")] emoji: Option<Emoji>,
    }

    PollAnswer {
        #[serde(deserialize_with = "lenient")] answer_id: u32,
        #[serde(deserialize_with = "lenient")] poll_media: PollMedia,
    }

    PollResults {
        #[serde(deserialize_with = "lenient")] is_finalized: bool,
        #[serde(deserialize_with = "each")] answer_counts: Vec<PollCount>,
    }

    PollCount {
        #[serde(deserialize_with = "lenient")] id: u32,
        #[serde(deserialize_with = "lenient")] count: u64,
        #[serde(deserialize_with = "lenient")] me_voted: bool,
    }

    RoleSubscription {
        #[serde(deserialize_with = "lenient")] tier_name: String,
        #[serde(deserialize_with = "lenient")] total_months_subscribed: u32,
        #[serde(deserialize_with = "lenient")] is_renewal: bool,
    }

    Purchase { #[serde(deserialize_with = "lenient")] guild_product_purchase: Option<Product> }

    Product { #[serde(deserialize_with = "lenient")] product_name: String }

    /// Buttons, selects and the newer layout components, told apart by `kind`.
    Component {
        #[serde(rename = "type", deserialize_with = "lenient")] kind: u8,
        #[serde(deserialize_with = "each")] components: Vec<Component>,
        #[serde(deserialize_with = "lenient")] accessory: Option<Box<Component>>,
        #[serde(deserialize_with = "lenient")] style: u8,
        #[serde(deserialize_with = "lenient")] label: Option<String>,
        #[serde(deserialize_with = "lenient")] emoji: Option<Emoji>,
        #[serde(deserialize_with = "lenient")] url: Option<String>,
        #[serde(deserialize_with = "lenient")] disabled: bool,
        #[serde(deserialize_with = "lenient")] placeholder: Option<String>,
        #[serde(deserialize_with = "each")] options: Vec<SelectOption>,
        #[serde(deserialize_with = "lenient")] content: Option<String>,
        #[serde(deserialize_with = "lenient")] media: Option<EmbedMedia>,
        #[serde(deserialize_with = "lenient")] file: Option<EmbedMedia>,
        #[serde(deserialize_with = "each")] items: Vec<GalleryItem>,
        #[serde(deserialize_with = "lenient")] name: Option<String>,
        #[serde(deserialize_with = "lenient")] size: u64,
        #[serde(deserialize_with = "lenient")] description: Option<String>,
        #[serde(deserialize_with = "lenient")] spoiler: bool,
        #[serde(deserialize_with = "lenient")] accent_color: Option<u32>,
        #[serde(deserialize_with = "lenient")] divider: Option<bool>,
        #[serde(deserialize_with = "lenient")] spacing: u8,
    }

    GalleryItem {
        #[serde(deserialize_with = "lenient")] media: EmbedMedia,
        #[serde(deserialize_with = "lenient")] description: Option<String>,
        #[serde(deserialize_with = "lenient")] spoiler: bool,
    }

    SelectOption {
        #[serde(deserialize_with = "lenient")] label: String,
        #[serde(deserialize_with = "lenient")] default: bool,
        #[serde(deserialize_with = "lenient")] emoji: Option<Emoji>,
    }
}

/// Message flags a transcript looks at.
pub mod flag {
   pub const CROSSPOSTED: u64 = 1 << 0;
   pub const IS_CROSSPOST: u64 = 1 << 1;
   pub const SUPPRESS_EMBEDS: u64 = 1 << 2;
   pub const HAS_THREAD: u64 = 1 << 5;
   pub const EPHEMERAL: u64 = 1 << 6;
   pub const LOADING: u64 = 1 << 7;
   pub const SILENT: u64 = 1 << 12;
   pub const VOICE: u64 = 1 << 13;
   pub const COMPONENTS_V2: u64 = 1 << 15;
}

impl Message {
   /// Whether Discord draws this as a chat message with an author, not as a
   /// system line.
   #[must_use]
   pub const fn is_chat(&self) -> bool {
      matches!(self.kind, 0 | 19 | 20 | 23)
   }

   /// The message a reply answers, when Discord still has it.
   #[must_use]
   pub fn reply_to(&self) -> Option<&Self> {
      self.referenced_message.as_deref()
   }

   #[must_use]
   pub const fn has(&self, flag: u64) -> bool {
      self.flags & flag != 0
   }
}

impl User {
   /// The name Discord shows where no server nickname applies.
   #[must_use]
   pub fn display(&self) -> &str {
      self
         .global_name
         .as_deref()
         .filter(|name| !name.is_empty())
         .unwrap_or(&self.username)
   }

   /// Webhooks aren't accounts. Discord marks their authors with a number
   /// nobody else has.
   #[must_use]
   pub fn is_webhook(&self) -> bool {
      self.bot && self.discriminator == "0000"
   }
}

/// When a snowflake was made, in milliseconds since 1970.
#[must_use]
pub fn snowflake_ms(id: &str) -> i64 {
   id.parse::<u64>()
      .map_or(0, |id| ((id >> 22) + 1_420_070_400_000).cast_signed())
}

/// The lowest id a message sent at `ms` (since 1970) can have.
#[must_use]
pub fn snowflake_at(ms: i64) -> String {
   (u64::try_from(ms - 1_420_070_400_000).unwrap_or(0) << 22).to_string()
}
