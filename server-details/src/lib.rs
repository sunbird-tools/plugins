//! Server Info as Vencord's ServerInfo shows it, and the details DevilBro's
//! ServerDetails for BetterDiscord adds to server tooltips.

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use exports::sunbird::plugin::ui_handler::Event;
use sunbird::plugin::{
   discord::get,
   gateway::{
      Filter,
      Payload,
      Subscription,
      request_members,
      subscribe,
   },
   host::{
      defer,
      local_offset,
      now,
   },
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   stores::{
      Cell,
      Rows,
      sql,
   },
   types::Place,
   ui::{
      Action,
      Align,
      Badge,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Decorator,
      Dialog,
      DialogSize,
      Icon,
      Image,
      MenuAction,
      MenuSide,
      MenuTarget,
      Mounted,
      Node,
      Piece,
      Rendered,
      Select,
      SelectEntry,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_menu_action,
      decorate,
      open_dialog_with_header,
      open_image,
      open_url,
      toast,
   },
};
use sunbird_sdk::{
   Decoration,
   MenuRow,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "showOnHover",
      title = "Show server details on hover",
      description = "Add the extra details to server tooltips. Server Info is always in the \
                     right-click menu.",
      default = false
   )]
   show_on_hover: bool,
}

/// How long a failed load is left alone before the tooltip asks again.
const RETRY_MS: u64 = 30_000;
/// Discord's epoch, which every snowflake's timestamp counts from.
const DISCORD_EPOCH_MS: u64 = 1_420_070_400_000;
const DAY_MS: u64 = 86_400_000;

const LABEL: u32 = 0xFFB5_BAC1;
const VALUE: u32 = 0xFFFF_FFFF;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Menu,
   Presence,
   Supplemental,
   Chunk,
   Dialog,
   Tabs,
   Icon,
   Banner,
   Avatar,
   Owner,
   Created,
   Joined,
   Members,
   Boosts,
   Channels,
   Roles,
   Language,
}

impl Hook {
   const ALL: [Self; 8] = [
      Self::Owner,
      Self::Created,
      Self::Joined,
      Self::Members,
      Self::Boosts,
      Self::Channels,
      Self::Roles,
      Self::Language,
   ];
}

#[derive(Clone, Default)]
struct Entry {
   guild:        u64,
   name:         String,
   description:  Option<String>,
   icon:         Option<String>,
   banner:       Option<String>,
   vanity:       Option<String>,
   verification: Option<u64>,
   tier:         Option<u64>,
   owner:        Option<String>,
   owner_id:     Option<u64>,
   /// The owner's picture, once the cache or Discord has told who they are.
   avatar:       Option<String>,
   created:      Option<u64>,
   joined:       Option<u64>,
   members:      Option<u64>,
   boosts:       Option<u64>,
   channels:     Option<u64>,
   roles:        Option<u64>,
   locale:       Option<String>,
   loaded:       bool,
   failed_at:    u64,
}

thread_local! {
   static ACTION: RefCell<Option<Action>> = const { RefCell::new(None) };
   static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };
   static ENTRIES: RefCell<HashMap<u64, Entry>> = RefCell::new(HashMap::new());
   /// Servers being loaded, so a tooltip opening again does not load twice.
   static LOADING: RefCell<HashSet<u64>> = RefCell::new(HashSet::new());
   static ROWS: RefCell<Vec<Decorator>> = const { RefCell::new(Vec::new()) };
}

fn pad(id: u64) -> String {
   format!("{id:020}")
}

fn id_of(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

fn parse_cell_text(rows: &Rows, column: &str) -> Option<String> {
   let index = rows.columns.iter().position(|name| name == column)?;
   let cell = rows.rows.first()?.get(index)?;
   match cell {
      Cell::Text(text) => Some(text.clone()),
      Cell::Blob(bytes) => String::from_utf8(bytes.clone()).ok(),
      Cell::Integer(value) => Some(value.to_string()),
      Cell::Real(value) => Some(value.to_string()),
      _ => None,
   }
}

async fn row_text(query: &str, args: Vec<String>) -> Option<String> {
   let rows = sql(query.to_owned(), args).await.ok()?;
   parse_cell_text(&rows, "v")
}

async fn count_channels(guild: u64) -> Option<u64> {
   // Exclude threads. Bound arguments are text, but json_extract returns
   // numbers.
   row_text(
      "SELECT COUNT(*) AS v FROM channels WHERE k LIKE ? AND COALESCE(json_extract(CAST(v AS \
       TEXT), '$.type'), 0) NOT IN (10, 11, 12)",
      vec![format!("{}:%", pad(guild))],
   )
   .await?
   .parse()
   .ok()
}

async fn user_name(key: &str) -> Option<String> {
   let rows = sql(
      "SELECT json_extract(CAST(v AS TEXT), '$.global_name') AS g, json_extract(CAST(v AS TEXT), \
       '$.username') AS u FROM users WHERE k = ? LIMIT 1"
         .to_owned(),
      vec![key.to_owned()],
   )
   .await
   .ok()?;
   parse_cell_text(&rows, "g")
      .filter(|name| !name.is_empty())
      .or_else(|| parse_cell_text(&rows, "u"))
}

/// The joined date the cache keeps on the account's own member row, which the
/// API does not send.
async fn joined_from_members(guild: u64) -> Option<u64> {
   let me = row_text(
      "SELECT CAST(v AS TEXT) AS v FROM meta WHERE k = 'me' LIMIT 1",
      vec![],
   )
   .await?;
   let id = Value::parse(&me)
      .and_then(|me| me.get("id"))
      .and_then(|id| id_of(&id))
      .or_else(|| me.trim().trim_matches('"').parse().ok())?;
   let joined = row_text(
      "SELECT json_extract(CAST(v AS TEXT), '$.joined_at') AS v FROM members WHERE k = ? LIMIT 1",
      vec![format!("{}:{}", pad(guild), pad(id))],
   )
   .await?;
   iso_millis(&joined)
}

async fn guild_data(guild: u64) -> Result<Value, String> {
   if let Some(text) = row_text("SELECT CAST(v AS TEXT) AS v FROM guilds WHERE k = ?", vec![
      pad(guild),
   ])
   .await
      && let Some(value) = Value::parse(&text)
      && value.get("properties").is_some()
   {
      return Ok(value);
   }
   let res = get(format!("/guilds/{guild}?with_counts=true"))
      .await
      .map_err(|err| err.name().to_owned())?;
   if res.status != 200 {
      return Err(format!("HTTP {}", res.status));
   }
   Value::parse(&res.body).ok_or_else(|| "Invalid server profile".to_owned())
}

/// `path`'s picture `hash` on Discord's CDN, moving if it can.
fn cdn(path: &str, hash: &str) -> String {
   let kind = if hash.starts_with("a_") { "gif" } else { "png" };
   format!("https://cdn.discordapp.com/{path}/{hash}.{kind}")
}

/// `user`'s picture in `guild`, their own without one there.
async fn picture_of(guild: u64, user: u64) -> Option<String> {
   let member = row_text(
      "SELECT json_extract(CAST(v AS TEXT), '$.avatar') AS v FROM members WHERE k = ?",
      vec![format!("{}:{}", pad(guild), pad(user))],
   )
   .await;
   if let Some(hash) = member.filter(|hash| !hash.is_empty()) {
      return Some(cdn(&format!("guilds/{guild}/users/{user}/avatars"), &hash));
   }
   let data = match row_text("SELECT CAST(v AS TEXT) AS v FROM users WHERE k = ?", vec![
      pad(user),
   ])
   .await
   {
      Some(data) => data,
      None => {
         let res = get(format!("/users/{user}")).await.ok()?;
         if res.status != 200 {
            return None;
         }
         res.body
      },
   };
   let data = Value::parse(&data)?;
   let text = |key: &str| data.get(key)?.text().filter(|s| !s.is_empty());
   let legacy = text("discriminator").and_then(|tag| tag.parse().ok());
   Some(avatar(user, text("avatar").as_deref(), legacy.unwrap_or(0)))
}

/// The account's own picture, or the one Discord gives those without.
fn avatar(user: u64, hash: Option<&str>, legacy: u64) -> String {
   if let Some(hash) = hash {
      return cdn(&format!("avatars/{user}"), hash);
   }
   let index = if legacy == 0 {
      (user >> 22) % 6
   } else {
      legacy % 5
   };
   format!("https://cdn.discordapp.com/embed/avatars/{index}.png")
}

async fn load(guild: u64) -> Result<Entry, String> {
   let data = guild_data(guild).await?;
   // Cached guilds nest the server properties that Discord's GET returns at the
   // top level.
   let properties = data.get("properties");
   let props = properties.as_ref().unwrap_or(&data);
   let text = |key: &str| props.get(key)?.text().filter(|s| !s.is_empty());
   let number = |key: &str| props.get(key)?.unsigned();
   let owner_id = props.get("owner_id").and_then(|v| id_of(&v));
   let owner = match owner_id {
      Some(id) => user_name(&pad(id)).await.or_else(|| Some(id.to_string())),
      None => None,
   };
   let joined = match data
      .get("joined_at_ms")
      .and_then(|v| v.unsigned())
      .filter(|ms| *ms > 0)
   {
      Some(ms) => Some(ms),
      None => joined_from_members(guild).await,
   };
   Ok(Entry {
      guild,
      name: text("name").unwrap_or_else(|| "Server".to_owned()),
      description: text("description"),
      icon: text("icon").map(|hash| cdn(&format!("icons/{guild}"), &hash)),
      banner: text("banner").map(|hash| cdn(&format!("banners/{guild}"), &hash)),
      vanity: text("vanity_url_code").map(|code| format!("discord.gg/{code}")),
      verification: number("verification_level"),
      tier: number("premium_tier"),
      owner,
      owner_id,
      avatar: None,
      joined,
      created: Some((guild >> 22) + DISCORD_EPOCH_MS),
      members: data
         .get("member_count")
         .or_else(|| data.get("approximate_member_count"))
         .and_then(|v| v.unsigned()),
      boosts: number("premium_subscription_count"),
      channels: count_channels(guild).await,
      roles: data
         .get("roles")
         .filter(|roles| roles.kind() == Kind::Array)
         .map(|roles| roles.items().len().saturating_sub(1) as u64),
      locale: text("preferred_locale"),
      loaded: true,
      failed_at: 0,
   })
}

fn iso_millis(text: &str) -> Option<u64> {
   if text.len() < 19 {
      return None;
   }
   let year: i64 = text.get(0..4)?.parse().ok()?;
   let month: i64 = text.get(5..7)?.parse().ok()?;
   let day: i64 = text.get(8..10)?.parse().ok()?;
   let hour: i64 = text.get(11..13)?.parse().ok()?;
   let minute: i64 = text.get(14..16)?.parse().ok()?;
   let second: i64 = text.get(17..19)?.parse().ok()?;
   let millis = text
      .get(19..)
      .and_then(|rest| rest.strip_prefix('.'))
      .map_or(0, |fraction| {
         fraction
            .bytes()
            .take_while(u8::is_ascii_digit)
            .chain(std::iter::repeat(b'0'))
            .take(3)
            .fold(0, |value, digit| value * 10 + i64::from(digit - b'0'))
      });
   let offset: i64 = if matches!(text.chars().last(), Some('Z' | 'z')) {
      0
   } else if let Some(pos) = text.rfind(['+', '-']).filter(|pos| *pos > 10) {
      let sign: i64 = if text.as_bytes()[pos] == b'-' { -1 } else { 1 };
      let hours: i64 = text.get(pos + 1..pos + 3)?.parse().ok()?;
      let minutes: i64 = text.get(pos + 4..pos + 6)?.parse().ok()?;
      sign * (hours * 3600 + minutes * 60)
   } else {
      0
   };
   let days = unix_days(year, month, day)?;
   let seconds = days * 86_400 + hour * 3600 + minute * 60 + second - offset;
   u64::try_from(seconds * 1000 + millis).ok()
}

fn unix_days(year: i64, month: i64, day: i64) -> Option<i64> {
   if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
      return None;
   }
   let shift = (14 - month) / 12;
   let years = year + 4800 - shift;
   let months = month + 12 * shift - 3;
   let julian =
      day + (153 * months + 2) / 5 + 365 * years + years / 4 - years / 100 + years / 400 - 32_045;
   Some(julian - 2_440_588)
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
   let z = days + 719_468;
   let era = z.div_euclid(146_097);
   let doe = z - era * 146_097;
   let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
   let year = yoe + era * 400;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let day = doy - (153 * mp + 2) / 5 + 1;
   let month = if mp < 10 { mp + 3 } else { mp - 9 };
   let year = if month <= 2 { year + 1 } else { year };
   (year, month, day)
}

/// `dd/mm/yyyy`, in UTC like every timestamp the cache keeps.
fn when(ms: u64) -> String {
   let seconds = i64::try_from(ms / 1000).unwrap_or(i64::MAX);
   let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
   format!("{day:02}/{month:02}/{year:04}")
}

fn language(locale: &str) -> String {
   let name = match locale {
      "bg" => "Bulgarian",
      "cs" => "Czech",
      "da" => "Danish",
      "de" => "German",
      "el" => "Greek",
      "en-GB" => "English (UK)",
      "en-US" => "English (US)",
      "es-ES" => "Spanish (ES)",
      "es-419" => "Spanish (Latin America)",
      "fi" => "Finnish",
      "fr" => "French",
      "hi" => "Hindi",
      "hr" => "Croatian",
      "hu" => "Hungarian",
      "id" => "Indonesian",
      "it" => "Italian",
      "ja" => "Japanese",
      "ko" => "Korean",
      "lt" => "Lithuanian",
      "nl" => "Dutch",
      "no" => "Norwegian",
      "pl" => "Polish",
      "pt-BR" => "Portuguese (Brazil)",
      "ro" => "Romanian",
      "ru" => "Russian",
      "sv-SE" => "Swedish",
      "th" => "Thai",
      "tr" => "Turkish",
      "uk" => "Ukrainian",
      "vi" => "Vietnamese",
      "zh-CN" => "Chinese (Simplified)",
      "zh-TW" => "Chinese (Traditional)",
      _ => locale,
   };
   name.to_owned()
}

fn line(label: &str, value: &str) -> Rendered {
   Rendered {
      pieces: vec![
         Piece {
            text:  format!("{label}: "),
            color: Some(LABEL),
            icons: Vec::new(),
         },
         Piece {
            text:  value.to_owned(),
            color: Some(VALUE),
            icons: Vec::new(),
         },
      ],
      tint:   None,
   }
}

fn row(tag: Hook, entry: &Entry) -> Option<Rendered> {
   match tag {
      Hook::Owner => Some(line("Owner", entry.owner.as_deref()?)),
      Hook::Created => Some(line("Created", &when(entry.created?))),
      Hook::Joined => Some(line("Joined", &when(entry.joined?))),
      Hook::Members => Some(line("Members", &entry.members?.to_string())),
      Hook::Boosts => Some(line("Boosts", &entry.boosts?.to_string())),
      Hook::Channels => Some(line("Channels", &entry.channels?.to_string())),
      Hook::Roles => Some(line("Roles", &entry.roles?.to_string())),
      Hook::Language => Some(line("Language", &language(entry.locale.as_deref()?))),
      _ => None,
   }
}

fn sync_hover(enabled: bool) {
   if !enabled {
      ROWS.take();
      ENTRIES.with_borrow_mut(HashMap::clear);
   } else if ROWS.with_borrow(Vec::is_empty) {
      let rows: Result<Vec<_>, _> = Hook::ALL
         .into_iter()
         .enumerate()
         .map(|(i, hook)| decorate(hook.into(), Decoration::ServerTooltip.name(), i as i32))
         .collect();
      match rows {
         Ok(rows) => ROWS.set(rows),
         Err(_) => toast("Server tooltips are unavailable on this build."),
      }
   }
}

/// The tabs over people, after Server Info.
const LISTS: [&str; 3] = ["Friends", "Blocked Users", "Ignored Users"];

const PERSON: u32 = 1 << 16;
/// The most people Discord looks up at once.
const ASK_MOST: usize = 100;
const BANNER_HEIGHT: u32 = 334;

#[derive(Clone)]
struct Person {
   id:     u64,
   name:   String,
   avatar: String,
   /// Whether the cache, or Discord since, has them in the server.
   member: bool,
}

type People = [Vec<Person>; 3];

struct Presence {
   color:    u32,
   activity: Option<String>,
}

thread_local! {
   static PRESENCES: RefCell<HashMap<u64, Presence>> = RefCell::new(HashMap::new());
   static SUBSCRIPTIONS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
}

fn activity(data: &Value) -> Option<String> {
   let activities = data.get("activities")?.items();
   let mut fallback = None;
   for item in activities {
      let kind = item.get("type").and_then(|v| v.unsigned());
      let field = |key: &str| item.get(key)?.text().filter(|s| !s.is_empty());
      if kind == Some(4) {
         let emoji = item
            .get("emoji")
            .filter(|e| e.get("id").and_then(|v| id_of(&v)).is_none())
            .and_then(|e| e.get("name"))
            .and_then(|v| v.text());
         let line = [emoji, field("state")]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
         if !line.is_empty() {
            return Some(line);
         }
      } else if fallback.is_none() {
         fallback = field("name").map(|name| {
            match kind {
               Some(0) => format!("Playing {name}"),
               Some(2) => format!("♫ {}", field("details").unwrap_or(name)),
               _ => name,
            }
         });
      }
   }
   fallback
}

fn remember(data: &Value) {
   let Some(id) = data
      .get("user_id")
      .or_else(|| data.get("user")?.get("id"))
      .and_then(|v| id_of(&v))
   else {
      return;
   };
   let Some(status) = data.get("status").and_then(|v| v.text()) else {
      return;
   };
   PRESENCES.with_borrow_mut(|seen| {
      let color = match status.as_str() {
         "online" => 0x43A565,
         "idle" => 0xF0B232,
         "dnd" => 0xF23F43,
         _ => {
            seen.remove(&id);
            return;
         },
      };
      if seen.len() < 4096 || seen.contains_key(&id) {
         let activity = activity(data).map(|s| {
            let mut line = s.split_whitespace().collect::<Vec<_>>().join(" ");
            if let Some((idx, _)) = line.char_indices().nth(56) {
               line.truncate(idx);
               line.push('…');
            }
            line
         });
         seen.insert(id, Presence { color, activity });
      }
   });
}

/// Everyone the account has as a friend, blocked or ignored, and whether the
/// cache has them in the server.
async fn relationships(guild: u64) -> People {
   let rows = sql(
      "SELECT json_extract(CAST(r.v AS TEXT), '$.type') AS kind, COALESCE(json_extract(CAST(r.v \
       AS TEXT), '$.user_ignored'), 0) AS ignored, r.k, COALESCE(NULLIF(json_extract(CAST(u.v AS \
       TEXT), '$.global_name'), ''), json_extract(CAST(u.v AS TEXT), '$.username'), ltrim(r.k, \
       '0')) AS name, json_extract(CAST(u.v AS TEXT), '$.avatar'), json_extract(CAST(u.v AS \
       TEXT), '$.discriminator'), m.k IS NOT NULL FROM relationships r LEFT JOIN members m ON m.k \
       = ? || r.k LEFT JOIN users u ON u.k = r.k WHERE kind IN (1, 2) OR ignored = 1 ORDER BY \
       name COLLATE NOCASE"
         .to_owned(),
      vec![format!("{}:", pad(guild))],
   )
   .await;
   let rows = match rows {
      Ok(rows) => rows,
      Err(err) => {
         write(
            Level::Warn,
            &format!("server-details: relationships: {err}"),
         );
         return People::default();
      },
   };
   let mut people = People::default();
   for row in rows.rows {
      let [
         kind,
         ignored,
         Cell::Text(key),
         Cell::Text(name),
         picture,
         discriminator,
         member,
      ] = row.as_slice()
      else {
         continue;
      };
      let Ok(id) = key.parse::<u64>() else { continue };
      let hash = match picture {
         Cell::Text(hash) if !hash.is_empty() => Some(hash.as_str()),
         _ => None,
      };
      let legacy = match discriminator {
         Cell::Text(s) => s.parse().unwrap_or_default(),
         Cell::Integer(n) => u64::try_from(*n).unwrap_or_default(),
         _ => 0,
      };
      let person = Person {
         id,
         name: name.clone(),
         avatar: avatar(id, hash, legacy),
         member: matches!(member, Cell::Integer(1)),
      };
      if matches!(ignored, Cell::Integer(1)) {
         people[2].push(person.clone());
      }
      match kind {
         Cell::Integer(1) => people[0].push(person),
         Cell::Integer(2) => people[1].push(person),
         _ => {},
      }
   }
   people
}

fn picture(url: &str, size: u32) -> Result<Node, UiError> {
   node(Component::Image(Image {
      url:    format!("{url}?size={}", if size > 32 { 128 } else { 64 }),
      width:  size,
      height: size,
   }))
}

/// `shown`, which opens full size on a click reported to `tag`.
fn opens(tag: Hook, shown: &Node) -> Result<Node, UiError> {
   let clickable = Node::create_clickable(tag.into())?;
   clickable.insert(shown, None);
   Ok(clickable)
}

fn person_row(person: &Person) -> Result<Node, UiError> {
   let row = node(Component::Row(stack(Space::Md, Align::Center)))?;
   let avatar = node(Component::Row(stack(Space::None, Align::Center)))?;
   let (color, activity) = PRESENCES.with_borrow(|seen| {
      seen
         .get(&person.id)
         .map_or((0x81858F, None), |p| (p.color, p.activity.clone()))
   });
   if let Ok(image) = picture(&person.avatar, 32) {
      avatar.insert(&image, None);
      if let Ok(dot) = Node::create_badge(Hook::Dialog.into(), &Badge {
         text:  String::new(),
         color: Some(color),
      }) {
         avatar.insert(&dot, None);
      }
      row.insert(&avatar, None);
   }
   let info = node(Component::Column(stack(Space::None, Align::Start)))?;
   info.insert(&text(&person.name, TextStyle::Heading)?, None);
   if let Some(line) = activity {
      info.insert(&text(&line, TextStyle::Muted)?, None);
   }
   row.insert(&info, None);
   Ok(row)
}

/// `ms` as Discord's timestamps read: by the clock today and yesterday, with
/// the date before that, in the device's own time.
fn timestamp(ms: u64) -> String {
   let local = |ms: u64| ms.saturating_add_signed(i64::from(local_offset(ms).unwrap_or(0)) * 1000);
   let (at, today) = (local(ms), local(now()) / DAY_MS);
   let time = format!("{:02}:{:02}", at / 3_600_000 % 24, at / 60_000 % 60);
   match today.checked_sub(at / DAY_MS) {
      Some(0) => format!("Today at {time}"),
      Some(1) => format!("Yesterday at {time}"),
      _ => {
         let (year, month, day) = civil_from_days(i64::try_from(at / DAY_MS).unwrap_or(i64::MAX));
         format!("{month:02}/{day:02}/{year} {time}")
      },
   }
}

const fn verification(level: Option<u64>) -> &'static str {
   match level {
      Some(0) => "None",
      Some(1) => "Low",
      Some(2) => "Medium",
      Some(3) => "High",
      Some(4) => "Highest",
      _ => "?",
   }
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack {
      gap,
      align,
      wrap: false,
   }
}

fn node(component: Component) -> Result<Node, UiError> {
   Node::create(Hook::Dialog.into(), &component)
}

fn text(value: &str, style: TextStyle) -> Result<Node, UiError> {
   node(Component::Text(Text {
      value: value.to_owned(),
      style,
      color: None,
   }))
}

fn markup(value: &str) -> Result<Node, UiError> {
   Node::create_markup(Hook::Dialog.into(), value)
}

fn owner(entry: &Entry) -> Result<Node, UiError> {
   let (Some(id), Some(avatar)) = (entry.owner_id, &entry.avatar) else {
      return text("Loading...", TextStyle::Body);
   };
   let row = node(Component::Row(stack(Space::Xs, Align::Center)))?;
   row.insert(&opens(Hook::Avatar, &picture(avatar, 20)?)?, None);
   row.insert(&markup(&format!("<@{id}>"))?, None);
   Ok(row)
}

fn details(entry: &Entry) -> Result<Node, UiError> {
   let body = |value: &str| text(value, TextStyle::Body);
   // Discord's timestamps are in its small muted text, wherever they are.
   let time = |ms: Option<u64>| {
      match ms {
         Some(ms) => text(&timestamp(ms), TextStyle::Label),
         None => body("-"),
      }
   };
   let count = |count: Option<u64>| body(&count.map_or_else(|| "?".to_owned(), |n| n.to_string()));
   let fields = [
      ("Server Owner", owner(entry)?),
      ("Created At", time(entry.created)?),
      ("Joined At", time(entry.joined)?),
      ("Vanity Link", match &entry.vanity {
         Some(link) => markup(&format!("[{link}](https://{link})"))?,
         None => body("-")?,
      }),
      (
         "Preferred Locale",
         body(entry.locale.as_deref().unwrap_or("-"))?,
      ),
      (
         "Verification Level",
         body(verification(entry.verification))?,
      ),
      (
         "Server Boosts",
         body(&format!(
            "{} (Level {})",
            entry.boosts.unwrap_or(0),
            entry.tier.unwrap_or(0)
         ))?,
      ),
      ("Channels", count(entry.channels)?),
      ("Roles", count(entry.roles)?),
   ];
   let grid = node(Component::Column(stack(Space::Lg, Align::Stretch)))?;
   for fields in fields.chunks(3) {
      let row = node(Component::Row(stack(Space::Lg, Align::Start)))?;
      for (label, value) in fields {
         let field = node(Component::Column(stack(Space::Sm, Align::Start)))?;
         field.insert(&text(label, TextStyle::Heading)?, None);
         field.insert(value, None);
         row.insert(&field, None);
      }
      grid.insert(&row, None);
   }
   Ok(grid)
}

/// The open dialog, whose first tab is the server's info and whose others are
/// the [`People`] in it.
struct Page {
   _mounted: Mounted,
   tabs:     Node,
   root:     Node,
   body:     Vec<Node>,
   selected: usize,
   entry:    Entry,
   people:   People,
   /// Which lists were opened, whose counts show from then on.
   opened:   [bool; 3],
}

impl Page {
   fn open(entry: Entry, people: People) -> Result<Self, UiError> {
      let header = node(Component::Column(stack(Space::None, Align::Stretch)))?;
      let top = node(Component::Row(stack(Space::Sm, Align::Center)))?;
      // Discord's own icon draws the acronym of a server without one.
      let icon = match &entry.icon {
         Some(url) => opens(Hook::Icon, &picture(url, 48)?)?,
         None => Node::create_server_icon(Hook::Dialog.into(), entry.guild, 50)?,
      };
      top.insert(&icon, None);
      let title = node(Component::Column(stack(Space::Xs, Align::Start)))?;
      title.insert(&text(&entry.name, TextStyle::Heading)?, None);
      if let Some(description) = &entry.description {
         title.insert(&text(description, TextStyle::Body)?, None);
      }
      top.insert(&title, None);
      header.insert(&top, None);
      let tabs = Node::create_tabs(Hook::Tabs.into(), &tabs(0, &people, [false; 3]))?;
      header.insert(&tabs, None);
      let root = node(Component::Column(stack(Space::None, Align::Stretch)))?;
      let footer = node(Component::Row(stack(Space::None, Align::Center)))?;
      let body = info(&entry)?;
      for part in &body {
         root.insert(part, None);
      }
      let mounted = open_dialog_with_header(
         &Dialog {
            title:    "Server Info".to_owned(),
            subtitle: None,
            size:     DialogSize::Large,
         },
         &header,
         &root,
         Some(&footer),
      )?;
      Ok(Self {
         _mounted: mounted,
         tabs,
         root,
         body,
         selected: 0,
         entry,
         people,
         opened: [false; 3],
      })
   }

   fn select(&mut self, tab: usize) -> Result<(), UiError> {
      self.selected = tab;
      if let Some(list) = tab.checked_sub(1)
         && !std::mem::replace(&mut self.opened[list], true)
      {
         let missing = self.people[list]
            .iter()
            .filter(|person| !person.member)
            .map(|person| person.id)
            .collect::<Vec<_>>();
         for users in missing.chunks(ASK_MOST) {
            if let Err(err) = request_members(self.entry.guild, users) {
               write(
                  Level::Warn,
                  &format!("server-details: only cached members: {}", err.name()),
               );
               break;
            }
         }
      }
      self.draw()
   }

   /// Draws the tab and the counts anew.
   fn draw(&mut self) -> Result<(), UiError> {
      let body = match self.selected.checked_sub(1) {
         None => info(&self.entry)?,
         Some(list) => {
            let rows = node(Component::Column(stack(Space::None, Align::Stretch)))?;
            let members = self.people[list].iter().filter(|person| person.member);
            for (index, person) in (0..).zip(members) {
               let row = Node::create(
                  PERSON + index,
                  &Component::Button(Button {
                     label:    person.name.clone(),
                     icon:     None,
                     style:    ButtonStyle::Ghost,
                     active:   false,
                     disabled: false,
                  }),
               )?;
               row.insert(&person_row(person)?, None);
               let menu =
                  Node::create_user_menu(Hook::Dialog.into(), person.id, Some(self.entry.guild));
               if let Ok(menu) = menu {
                  menu.insert(&row, None);
                  rows.insert(&menu, None);
               } else {
                  rows.insert(&row, None);
               }
            }
            vec![rows]
         },
      };
      self
         .tabs
         .update_tabs(&tabs(self.selected, &self.people, self.opened))?;
      for part in std::mem::replace(&mut self.body, body) {
         self.root.remove(&part);
      }
      for part in &self.body {
         self.root.insert(part, None);
      }
      Ok(())
   }

   /// Takes in who Discord says is in the server.
   fn joined(&mut self, data: &Value) -> Result<(), UiError> {
      if data.get("guild_id").and_then(|id| id_of(&id)) != Some(self.entry.guild) {
         return Ok(());
      }
      let found = data
         .get("members")
         .map(|members| members.items())
         .unwrap_or_default()
         .iter()
         .filter_map(|member| id_of(&member.get("user")?.get("id")?))
         .collect::<HashSet<_>>();
      let mut more = false;
      for person in self.people.iter_mut().flatten() {
         if !person.member && found.contains(&person.id) {
            person.member = true;
            more = true;
         }
      }
      if more { self.draw() } else { Ok(()) }
   }
}

fn tabs(selected: usize, people: &People, opened: [bool; 3]) -> Select {
   let lists = LISTS
      .into_iter()
      .zip(people)
      .zip(opened)
      .map(|((label, people), opened)| {
         if opened {
            let count = people.iter().filter(|person| person.member).count();
            format!("{label} ({count})")
         } else {
            label.to_owned()
         }
      });
   Select {
      entries:  std::iter::once("Server Info".to_owned())
         .chain(lists)
         .enumerate()
         .map(|(index, label)| {
            SelectEntry {
               value: index.to_string(),
               label,
            }
         })
         .collect(),
      selected: Some(selected.to_string()),
   }
}

/// The first tab: the banner, where there is one, over the details.
fn info(entry: &Entry) -> Result<Vec<Node>, UiError> {
   let mut parts = Vec::with_capacity(2);
   if let Some(url) = &entry.banner {
      // A build that can't crop a picture goes without.
      if let Ok(banner) = Node::create_banner(
         Hook::Dialog.into(),
         &format!("{url}?size=1024"),
         BANNER_HEIGHT,
      ) {
         parts.push(opens(Hook::Banner, &banner)?);
      }
   }
   parts.push(details(entry)?);
   Ok(parts)
}

struct ServerDetails;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [gateway, discord_read],
   settings: Options,
   description: "Right-click a server for Server Info, friends, blocked and ignored users. Optionally show details on hover.",
   version: "1.1.0",
   author: "TheKingOppaiDragon",
)]
impl Plugin for ServerDetails {
   async fn init() -> Result<(), String> {
      let menu = add_menu_action(Hook::Menu.into(), MenuTarget::Guild, &MenuAction {
         row:         Choice {
            label:  "Server Info".to_owned(),
            icon:   Some(Icon::Mana("CircleInformation".to_owned())),
            danger: false,
         },
         priority:    0,
         conditional: false,
         children:    Vec::new(),
      })
      .map_err(|err| err.name())?;
      // Last of the privacy group, where Vencord's Server Info goes.
      if let Err(err) = menu.place(MenuSide::With, MenuRow::Privacy.name()) {
         write(
            Level::Warn,
            &format!("server-details: Server Info stays last: {}", err.name()),
         );
      }
      ACTION.set(Some(menu));
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let hooks = [
         (Hook::Supplemental, sunbird_sdk::Event::ReadySupplemental),
         (Hook::Presence, sunbird_sdk::Event::PresenceUpdate),
         (Hook::Chunk, sunbird_sdk::Event::GuildMembersChunk),
      ]
      .into_iter()
      .filter_map(|(tag, event)| subscribe(tag.into(), event.name(), all).ok())
      .collect();
      SUBSCRIPTIONS.set(hooks);
      sync_hover(Options::load().show_on_hover);
      Ok(())
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let data = payload.json();
      if tag == u32::from(Hook::Chunk) {
         for presence in data
            .get("presences")
            .map(|all| all.items())
            .unwrap_or_default()
         {
            remember(&presence);
         }
         PAGE.with_borrow_mut(|page| {
            if let Some(page) = page
               && page.joined(&data).is_err()
            {
               toast("Couldn't display this tab.");
            }
         });
      } else if tag == u32::from(Hook::Supplemental) {
         PRESENCES.with_borrow_mut(HashMap::clear);
         if let Some(friends) = data.get("merged_presences").and_then(|v| v.get("friends")) {
            for friend in friends.items() {
               remember(&friend);
            }
         }
      } else {
         remember(&data);
      }
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      sync_hover(options.show_on_hover);
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, guild: u64) {
      let Ok(entry) = load(guild).await else {
         toast("Couldn't load this server's details.");
         return;
      };
      let owner = entry.owner_id;
      match Page::open(entry, relationships(guild).await) {
         Ok(page) => PAGE.set(Some(page)),
         Err(error) => {
            toast(&format!("Couldn't open Server Info ({})", error.name()));
            return;
         },
      }
      let Some(owner) = owner else {
         return;
      };
      let avatar = picture_of(guild, owner).await;
      PAGE.with_borrow_mut(|page| {
         if let Some(page) = page
            && page.entry.guild == guild
         {
            page.entry.avatar = avatar;
            if page.selected == 0 && page.draw().is_err() {
               toast("Couldn't display this tab.");
            }
         }
      });
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match (Hook::try_from(tag), event) {
         (Ok(Hook::Dialog), Event::Dismissed) => {
            PAGE.take();
         },
         (Ok(Hook::Tabs), Event::Input(tab)) => {
            PAGE.with_borrow_mut(|page| {
               if let Some(page) = page
                  && let Ok(tab) = tab.parse()
                  && tab <= LISTS.len()
                  && page.select(tab).is_err()
               {
                  toast("Couldn't display this tab.");
               }
            });
         },
         (Ok(picture), Event::Press) => {
            let url = PAGE.with_borrow(|page| {
               let entry = &page.as_ref()?.entry;
               let (url, size) = match picture {
                  Hook::Icon => (&entry.icon, 512),
                  Hook::Avatar => (&entry.avatar, 512),
                  Hook::Banner => (&entry.banner, 1024),
                  _ => return None,
               };
               Some(format!("{}?size={size}", url.as_ref()?))
            });
            if let Some(url) = url
               && open_image(&url).is_err()
            {
               toast("Couldn't open this picture.");
            }
         },
         (Err(PERSON..), Event::Press) => {
            let id = PAGE.with_borrow(|page| {
               let page = page.as_ref()?;
               let list = &page.people[page.selected.checked_sub(1)?];
               let mut members = list.iter().filter(|person| person.member);
               Some(members.nth((tag - PERSON) as usize)?.id)
            });
            if let Some(id) = id
               && open_url(&format!("discord://-/users/{id}")).is_err()
            {
               toast("Couldn't open this profile.");
            }
         },
         _ => {},
      }
   }

   fn render(tag: u32, guild: u64) -> Option<Rendered> {
      let tag = Hook::try_from(tag).ok()?;
      let (entry, stale) = ENTRIES.with_borrow(|entries| {
         let entry = entries.get(&guild).cloned().unwrap_or_default();
         let stale = !entry.loaded && now().saturating_sub(entry.failed_at) > RETRY_MS;
         (entry, stale)
      });
      if stale && LOADING.with_borrow_mut(|loading| loading.insert(guild)) {
         defer(Hook::Owner.into(), guild);
      }
      if !entry.loaded {
         return None;
      }
      row(tag, &entry)
   }

   async fn deferred(_tag: u32, guild: u64) {
      let result = load(guild).await;
      LOADING.with_borrow_mut(|loading| loading.remove(&guild));
      if ROWS.with_borrow(Vec::is_empty) {
         return;
      }
      if let Err(err) = &result {
         write(Level::Warn, &format!("server-details: {err}"));
      }
      ENTRIES.with_borrow_mut(|entries| {
         let entry = entries.entry(guild).or_default();
         match result {
            Ok(loaded) => *entry = loaded,
            Err(_) => entry.failed_at = now(),
         }
      });
      ROWS.with_borrow(|rows| {
         for decorator in rows {
            decorator.invalidate(Some(guild));
         }
      });
   }
}
