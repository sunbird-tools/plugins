use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::ui_handler::Event;
use sunbird::plugin::{
   discord::get,
   entities::Message,
   host::sleep,
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   types::{
      Icon,
      Place,
   },
   ui::{
      Action,
      Align,
      Choice,
      Component,
      Image,
      MessageAction,
      Mounted,
      Node,
      Space,
      Stack,
      Text,
      TextStyle,
      add_message_action,
      open_page,
      toast,
   },
};

/// How many people one reaction's list shows, Discord's own page size.
const PAGE: u64 = 100;
/// The reaction users endpoint allows 5 requests in 5 seconds per channel.
const SPREAD_MS: u32 = 300;
const MUTED: u32 = 0xB5_BAC1;
const AVATAR_PX: u32 = 24;
const EMOJI_PX: u32 = 20;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Action,
   Root,
}

#[derive(Clone)]
struct Reaction {
   name: String,
   /// Set for a custom emoji, whose picture comes from the CDN.
   id:   Option<String>,
   /// People who reacted normally.
   normal: u64,
   /// People who sent a super reaction.
   burst:  u64,
}

struct Section {
   label:       Node,
   users:       Node,
   placeholder: Node,
   base:        String,
   burst:       bool,
   total:       u64,
}

struct Page {
   _mounted:   Mounted,
   generation: u64,
   sections:   Vec<Section>,
}

thread_local! {
   static ACTION: RefCell<Option<Action>> = const { RefCell::new(None) };
   static PAGE_SHOWN: RefCell<Option<Page>> = const { RefCell::new(None) };
   static GENERATION: Cell<u64> = const { Cell::new(0) };
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack {
      gap,
      align,
      wrap: false,
   }
}

fn text_node(
   tag: u32,
   value: &str,
   style: TextStyle,
   color: Option<u32>,
) -> Result<Node, String> {
   Node::create(
      tag,
      &Component::Text(Text {
         value: value.to_owned(),
         style,
         color,
      }),
   )
   .map_err(|err| err.name().to_owned())
}

fn image_node(url: &str, px: u32) -> Result<Node, String> {
   Node::create(
      0,
      &Component::Image(Image {
         url: url.to_owned(),
         width: px,
         height: px,
      }),
   )
   .map_err(|err| err.name().to_owned())
}

fn reaction_of(value: &Value) -> Option<Reaction> {
   let emoji = value.get("emoji")?;
   let name = emoji.get("name").and_then(|name| name.text())?;
   if name.is_empty() {
      return None;
   }
   let id = emoji
      .get("id")
      .and_then(|id| id.text())
      .filter(|id| !id.is_empty());
   let details = value.get("count_details");
   let normal = details
      .as_ref()
      .and_then(|details| details.get("normal"))
      .and_then(|count| count.unsigned())
      .or_else(|| value.get("count").and_then(|count| count.unsigned()))
      .unwrap_or(0);
   let burst = details
      .and_then(|details| details.get("burst"))
      .and_then(|count| count.unsigned())
      .unwrap_or(0);
   Some(Reaction {
      name,
      id,
      normal,
      burst,
   })
}

fn reactions_of(json: &Value) -> Vec<Reaction> {
   json.get("reactions")
      .filter(|list| list.kind() == Kind::Array)
      .map(|list| list.items().iter().filter_map(reaction_of).collect())
      .unwrap_or_default()
}

/// A reaction's place in the URL, like `name` or `name:id` for custom ones,
/// with every byte Discord's path does not take spelled out.
fn encode(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   for byte in text.bytes() {
      match byte {
         b'A'..=b'Z'
         | b'a'..=b'z'
         | b'0'..=b'9'
         | b'-'
         | b'_'
         | b'.'
         | b'~'
         | b':' => out.push(char::from(byte)),
         _ => {
            use std::fmt::Write as _;
            let _ = write!(out, "%{byte:02X}");
         },
      }
   }
   out
}

fn retry_ms(body: &str) -> u32 {
   let seconds = Value::parse(body)
      .and_then(|value| value.get("retry_after"))
      .and_then(|value| value.number())
      .unwrap_or(1.0);
   let ms = (seconds.max(0.0) * 1000.0).ceil().min(10_000.0) as u32;
   ms.saturating_add(250)
}

async fn fetch(
   channel: u64,
   message: u64,
   reaction: &Reaction,
   burst: bool,
) -> Result<Vec<Value>, String> {
   let key = match &reaction.id {
      Some(id) => format!("{}:{id}", reaction.name),
      None => reaction.name.clone(),
   };
   let path = format!(
      "/channels/{channel}/messages/{message}/reactions/{}?limit={PAGE}{}",
      encode(&key),
      if burst { "&type=1" } else { "" }
   );
   let mut tries = 0;
   loop {
      let res = get(path.clone())
         .await
         .map_err(|err| format!("{err:?}"))?;
      if res.status == 429 {
         tries += 1;
         if tries > 4 {
            return Err("Discord kept rate limiting".to_owned());
         }
         sleep(retry_ms(&res.body)).await;
         continue;
      }
      if !(200..300).contains(&res.status) {
         return Err(format!("Discord returned HTTP {}", res.status));
      }
      return Value::parse(&res.body)
         .filter(|value| value.kind() == Kind::Array)
         .map(|value| value.items())
         .ok_or_else(|| "the reaction list was not JSON".to_owned());
   }
}

fn display_name(user: &Value) -> String {
   user.get("global_name")
      .and_then(|name| name.text())
      .filter(|name| !name.trim().is_empty())
      .or_else(|| {
         user.get("username")
            .and_then(|name| name.text())
            .filter(|name| !name.trim().is_empty())
      })
      .or_else(|| user.get("id").and_then(|id| id.text()))
      .unwrap_or_else(|| "Unknown".to_owned())
}

fn avatar_url(user: &Value) -> Option<String> {
   let id = user.get("id")?.text()?;
   match user
      .get("avatar")
      .and_then(|hash| hash.text())
      .filter(|hash| !hash.is_empty())
   {
      Some(hash) => {
         let extension = if hash.starts_with("a_") { "gif" } else { "png" };
         Some(format!(
            "https://cdn.discordapp.com/avatars/{id}/{hash}.{extension}?size=64"
         ))
      },
      None => {
         let index = id.parse::<u64>().ok().map(|id| (id >> 22) % 6)?;
         Some(format!(
            "https://cdn.discordapp.com/embed/avatars/{index}.png"
         ))
      },
   }
}

fn user_row(user: &Value) -> Result<Node, String> {
   let row = Node::create(0, &Component::Row(stack(Space::Sm, Align::Center)))
      .map_err(|err| err.name().to_owned())?;
   if let Some(url) = avatar_url(user)
      && let Ok(avatar) = image_node(&url, AVATAR_PX)
   {
      row.insert(&avatar, None);
   }
   let name = text_node(0, &display_name(user), TextStyle::Body, None)?;
   row.insert(&name, None);
   Ok(row)
}

fn header_label(reaction: &Reaction, burst: bool) -> String {
   if burst {
      format!("{} · super reactions", reaction.name)
   } else {
      reaction.name.clone()
   }
}

fn open(reactions: &[Reaction]) -> Result<(u64, Vec<(Reaction, bool)>), String> {
   let root = Node::create(
      u32::from(Hook::Root),
      &Component::Column(stack(Space::Md, Align::Stretch)),
   )
   .map_err(|err| err.name().to_owned())?;
   let mut sections = Vec::new();
   let mut tasks = Vec::new();
   for reaction in reactions {
      for burst in [false, true] {
         let total = if burst { reaction.burst } else { reaction.normal };
         if total == 0 {
            continue;
         }
         let header = Node::create(0, &Component::Row(stack(Space::Xs, Align::Center)))
            .map_err(|err| err.name().to_owned())?;
         if let Some(id) = &reaction.id
            && let Ok(emoji) = image_node(
               &format!("https://cdn.discordapp.com/emojis/{id}.png?size=32"),
               EMOJI_PX,
            )
         {
            header.insert(&emoji, None);
         }
         let base = header_label(reaction, burst);
         let label = text_node(
            0,
            &format!("{base} · loading…"),
            TextStyle::Heading,
            None,
         )?;
         header.insert(&label, None);
         let users = Node::create(0, &Component::Column(stack(Space::Xs, Align::Stretch)))
            .map_err(|err| err.name().to_owned())?;
         let placeholder = text_node(0, "Loading…", TextStyle::Muted, Some(MUTED))?;
         users.insert(&placeholder, None);
         root.insert(&header, None);
         root.insert(&users, None);
         sections.push(Section {
            label,
            users,
            placeholder,
            base,
            burst,
            total,
         });
         tasks.push((reaction.clone(), burst));
      }
   }
   root.insert(
      &text_node(
         0,
         &format!("Lists show at most {PAGE} people per reaction."),
         TextStyle::Muted,
         Some(MUTED),
      )?,
      None,
   );
   let generation = GENERATION.get().wrapping_add(1);
   GENERATION.set(generation);
   let mounted = open_page("Who reacted", &root).map_err(|err| err.name().to_owned())?;
   PAGE_SHOWN.set(Some(Page {
      _mounted: mounted,
      generation,
      sections,
   }));
   Ok((generation, tasks))
}

fn alive(generation: u64) -> bool {
   PAGE_SHOWN.with_borrow(|page| {
      page
         .as_ref()
         .is_some_and(|page| page.generation == generation)
   })
}

fn finish(generation: u64, index: usize, users: Option<&[Value]>) {
   PAGE_SHOWN.with_borrow(|slot| {
      let Some(page) = slot.as_ref() else {
         return;
      };
      if page.generation != generation {
         return;
      }
      let Some(section) = page.sections.get(index) else {
         return;
      };
      section.users.remove(&section.placeholder);
      match users {
         Some(users) => {
            let mut shown = 0u64;
            for user in users {
               if let Ok(row) = user_row(user) {
                  section.users.insert(&row, None);
                  shown += 1;
               }
            }
            if shown == 0
               && let Ok(none) =
                  text_node(0, "Nobody listed", TextStyle::Muted, Some(MUTED))
            {
               section.users.insert(&none, None);
            }
            let label = if shown < section.total {
               format!(
                  "{} · {shown} of {} {}",
                  section.base,
                  section.total,
                  if section.burst { "super reactions" } else { "people" }
               )
            } else {
               format!(
                  "{} · {} {}",
                  section.base,
                  section.total,
                  if section.burst { "super reactions" } else { "people" }
               )
            };
            let _ = section.label.update(&Component::Text(Text {
               value: label,
               style: TextStyle::Heading,
               color: None,
            }));
         },
         None => {
            if let Ok(failed) =
               text_node(0, "Could not load", TextStyle::Muted, Some(MUTED))
            {
               section.users.insert(&failed, None);
            }
            let _ = section.label.update(&Component::Text(Text {
               value: format!("{} · could not load", section.base),
               style: TextStyle::Heading,
               color: None,
            }));
         },
      }
   });
}

struct WhoReacted;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [discord_read, http],
   description: "Lists the people who reacted to a message, with their avatars, from its menu",
   version: "1.0.0",
   author: "Ven, KannaDev, newwares, paige, BioTomateDE, ported by TheKingOppaiDragon",
   tags: Hook,
)]
impl Plugin for WhoReacted {
   async fn init() -> Result<(), String> {
      let action = add_message_action(
         u32::from(Hook::Action),
         &MessageAction {
            row:         Choice {
               label:  "Who reacted".to_owned(),
               icon:   Some(Icon::Mana("Emoji".to_owned())),
               danger: false,
            },
            priority:    0,
            conditional: true,
            children:    vec![],
         },
      )
      .map_err(|err| err.name().to_owned())?;
      ACTION.set(Some(action));
      Ok(())
   }

   fn action_visible(_tag: Hook, message: &Message) -> bool {
      !reactions_of(&message.json()).is_empty()
   }

   async fn message_action(_tag: Hook, _child: Option<u32>, message: &Message) {
      let (Some(channel), Some(message_id)) = (message.channel(), message.id()) else {
         toast("Unable to identify the message");
         return;
      };
      let reactions = reactions_of(&message.json());
      if reactions.is_empty() {
         toast("No reactions on this message");
         return;
      }
      let Ok((generation, tasks)) = open(&reactions) else {
         toast("Could not open the reaction list");
         return;
      };
      for (index, (reaction, burst)) in tasks.into_iter().enumerate() {
         if index > 0 {
            sleep(SPREAD_MS).await;
         }
         if !alive(generation) {
            return;
         }
         let result = fetch(channel, message_id, &reaction, burst).await;
         if !alive(generation) {
            return;
         }
         match result {
            Ok(users) => finish(generation, index, Some(&users)),
            Err(err) => {
               write(Level::Warn, &format!("who-reacted: {err}"));
               finish(generation, index, None);
            },
         }
      }
   }

   async fn ui_event(tag: Hook, event: Event, _place: Place) {
      if tag == Hook::Root && matches!(event, Event::Dismissed) {
         PAGE_SHOWN.set(None);
      }
   }
}
