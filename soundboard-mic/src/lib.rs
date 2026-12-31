//! Plays a pressed soundboard sound through your own microphone, so people in
//! the call hear it without Discord's soundboard.
//!
//! 1. A soundboard press, `POST /channels/{id}/send-soundboard-sound`, is
//!    dropped before Discord sends it.
//! 2. The sound is fetched from Discord's CDN.
//! 3. The native library (`native/`, loaded into Discord's process) mixes it
//!    into the outgoing voice just before it is Opus-encoded.
//!
//! When the library isn't loaded or anything fails, the dropped request is sent
//! again, so Discord's own soundboard plays it.

use std::{
   cell::{
      Cell,
      RefCell,
   },
   collections::HashMap,
};

use exports::sunbird::plugin::{
   discord_write_handler::RequestVerdict,
   rewrite_handler::Verdict,
};
use sunbird::plugin::{
   discord::{
      Endpoint,
      Interceptor,
      Method,
      Pattern,
      Request,
      Route,
   },
   discord_write::{
      Write,
      WriteMethod,
      intercept_requests,
      send,
   },
   entities::Body,
   gateway::{
      Filter,
      GatewayError,
      Payload,
      Subscription,
   },
   host::defer,
   http::{
      self,
      Method as HttpMethod,
      Request as HttpRequest,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   native,
   rewrite::{
      enqueue,
      intercept,
      set_raw_json,
   },
   stores::{
      self,
      sql,
   },
   ui::toast,
};

/// The native library, pinned by hash. Set when building, so a release and the
/// library it was built with always match.
const LIBRARY: Option<(&str, &str)> = match (
   option_env!("SOUNDBOARD_MIC_NATIVE_WINDOWS_X86_64_URL"),
   option_env!("SOUNDBOARD_MIC_NATIVE_WINDOWS_X86_64_SHA256"),
) {
   (Some(url), Some(sha256)) => Some((url, sha256)),
   _ => None,
};

const SOUND_URL: &str = "https://cdn.discordapp.com/soundboard-sounds/";

/// `perks.active_perks_bitmask` with every bit set, as one 32-bit word.
const ALL_PERKS: &str = "[4294967295]";

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "unlock_sounds",
      title = "Unlock other servers' sounds",
      description = "Rewrites the account's Nitro fields and each sound's availability in what \
                     Discord receives, so other servers' soundboard sounds aren't locked. Turn it \
                     off if it clashes with another plugin that changes Nitro.",
      default = true
   )]
   unlock_sounds: bool,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   /// The soundboard press.
   Press,
   Ready,
   UserUpdate,
   /// A payload holding a `soundboard_sounds` list.
   SoundList,
   /// A payload that is one sound.
   Sound,
}

/// A request dropped while its sound downloads, kept so it can be sent again if
/// that fails.
struct Pending {
   sound_id: String,
   path:     String,
   body:     String,
}

thread_local! {
   static HOOK: RefCell<Option<Interceptor>> = const { RefCell::new(None) };
   static EVENTS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
   /// What `native.load` returned, or `None` while the library isn't loaded.
   static LIBRARY_ID: Cell<Option<u32>> = const { Cell::new(None) };
   static PENDING: RefCell<HashMap<u64, Pending>> = RefCell::new(HashMap::new());
   static NEXT: Cell<u64> = const { Cell::new(0) };
   /// Requests being sent again, so the plugin doesn't drop its own.
   static RESENDING: Cell<u32> = const { Cell::new(0) };
}

fn log(level: Level, text: &str) {
   write(level, &format!("soundboard-mic: {text}"));
}

/// Fetches the sound and hands it to the library.
async fn fetch_and_play(library: u32, sound_id: &str) -> Result<(), String> {
   // Only digits go into the URL.
   if sound_id.is_empty() || !sound_id.bytes().all(|byte| byte.is_ascii_digit()) {
      return Err(format!("sound_id isn't numeric: {sound_id}"));
   }
   let response = http::fetch(HttpRequest {
      method:  HttpMethod::Get,
      url:     format!("{SOUND_URL}{sound_id}"),
      headers: vec![],
      body:    None,
   })
   .await
   .map_err(|err| format!("download failed: {err:?}"))?;
   if response.status != 200 {
      return Err(format!("download failed: HTTP {}", response.status));
   }
   let reply = native::call(library, "sunbird_soundboard_play", &response.body)?;
   match reply.as_deref() {
      Some(b"ok") => Ok(()),
      Some(other) => Err(String::from_utf8_lossy(other).into_owned()),
      None => Err("the library didn't answer".to_owned()),
   }
}

/// In the `"soundboard_sounds":[ ... ]` lists of `text` (JSON), turns
/// `"available":false` into `true`. Returns the new text when something
/// changed. A list ends at its matching bracket, which doesn't count brackets
/// inside strings.
fn unlock_sounds(text: &str) -> Option<String> {
   const KEY: &str = "\"soundboard_sounds\":[";
   let bytes = text.as_bytes();
   let mut out = String::with_capacity(text.len());
   let mut from = 0;
   let mut changed = false;
   while let Some(found) = text[from..].find(KEY) {
      let open = from + found + KEY.len() - 1;
      let (mut depth, mut in_string, mut escaped, mut end) = (0_i32, false, false, None);
      for (at, &byte) in bytes.iter().enumerate().skip(open) {
         if in_string {
            if escaped {
               escaped = false;
            } else if byte == b'\\' {
               escaped = true;
            } else if byte == b'"' {
               in_string = false;
            }
            continue;
         }
         match byte {
            b'"' => in_string = true,
            b'[' | b'{' => depth += 1,
            b']' | b'}' => {
               depth -= 1;
               if depth == 0 {
                  end = Some(at + 1);
                  break;
               }
            },
            _ => {},
         }
      }
      let Some(end) = end else { break };
      let list = &text[open..end];
      out.push_str(&text[from..open]);
      if list.contains("\"available\":false") {
         out.push_str(&list.replace("\"available\":false", "\"available\":true"));
         changed = true;
      } else {
         out.push_str(list);
      }
      from = end;
   }
   out.push_str(&text[from..]);
   changed.then_some(out)
}

/// Makes a payload that is one sound available. Returns the new text when it
/// changed.
fn unlock_sound(text: &str) -> Option<String> {
   text
      .contains("\"available\":false")
      .then(|| text.replace("\"available\":false", "\"available\":true"))
}

/// Gives `user` Nitro's `premium_type` and every perk. Returns whether anything
/// changed.
fn make_nitro(user: &Value) -> Result<bool, String> {
   let mut changed = false;
   if user
      .get("premium_type")
      .and_then(|value| value.unsigned())
      .unwrap_or(0)
      == 0
   {
      if !user.set("premium_type", "2") {
         return Err("can't write premium_type".to_owned());
      }
      changed = true;
   }
   let perks = user
      .get("perks")
      .and_then(|perks| Value::parse(&perks.to_text()))
      .or_else(|| Value::parse("{}"))
      .ok_or("can't build perks")?;
   let current = perks.get("active_perks_bitmask").map(|mask| mask.to_text());
   if current.as_deref() != Some(ALL_PERKS) {
      if !perks.set("active_perks_bitmask", ALL_PERKS) || !user.set("perks", &perks.to_text()) {
         return Err("can't write perks".to_owned());
      }
      changed = true;
   }
   Ok(changed)
}

/// Rewrites a payload. Returns whether it changed.
/// - READY: the user gets Nitro, and its servers' sounds become available.
/// - USER_UPDATE: the payload is the user.
/// - The sound lists and single sounds: `available` becomes true.
fn unlock(tag: Hook, payload: &Payload) -> Result<bool, String> {
   let text = payload.json().to_text();
   let out = match tag {
      Hook::SoundList => unlock_sounds(&text),
      Hook::Sound => unlock_sound(&text),
      Hook::Ready | Hook::UserUpdate => {
         let whole = Value::parse(&text).ok_or("can't read the payload")?;
         let user = if matches!(tag, Hook::Ready) {
            let inner = whole.get("user").ok_or("READY has no user")?;
            Value::parse(&inner.to_text()).ok_or("can't read the user")?
         } else {
            Value::parse(&text).ok_or("can't read the payload")?
         };
         let user_changed = make_nitro(&user)?;
         let mut result = match (matches!(tag, Hook::Ready), user_changed) {
            (true, true) => {
               if !whole.set("user", &user.to_text()) {
                  return Err("can't write the user back".to_owned());
               }
               Some(whole.to_text())
            },
            (false, true) => Some(user.to_text()),
            (_, false) => None,
         };
         if matches!(tag, Hook::Ready)
            && let Some(unlocked) = unlock_sounds(result.as_deref().unwrap_or(&text))
         {
            result = Some(unlocked);
         }
         result
      },
      Hook::Press => None,
   };
   let Some(out) = out else {
      return Ok(false);
   };
   set_raw_json(payload, &out).map_err(|err: GatewayError| err.name().to_owned())?;
   Ok(true)
}

/// The cached value of `key` in the meta table, parsed.
async fn cached(key: &str) -> Option<Value> {
   let rows = sql(
      format!("SELECT CAST(v AS TEXT) AS v FROM meta WHERE k = '{key}'"),
      Vec::new(),
   )
   .await
   .ok()?;
   let Some(stores::Cell::Text(text)) = rows.rows.first().and_then(|row| row.first()).cloned()
   else {
      return None;
   };
   Value::parse(&text)
}

/// Discord is already running when the plugin starts, so this applies the same
/// changes to what it cached, as a USER_UPDATE.
async fn push_nitro() {
   let Some(user) = cached("me").await else {
      return log(Level::Warn, "can't read the cached user");
   };
   match make_nitro(&user) {
      Ok(true) => {
         if let Err(err) = enqueue("USER_UPDATE", &user.to_text()) {
            log(
               Level::Warn,
               &format!("can't send USER_UPDATE: {}", err.name()),
            );
         }
      },
      Ok(false) => {},
      Err(err) => log(Level::Warn, &format!("can't give the user Nitro: {err}")),
   }
}

/// Makes the cached sounds that are locked available, per server, as
/// GUILD_SOUNDBOARD_SOUNDS_UPDATE.
async fn push_sounds() {
   let Some(guilds) = cached("domain.soundboard")
      .await
      .and_then(|domain| domain.get("guild_sounds"))
   else {
      return;
   };
   let mut pushed = 0;
   for (guild_id, sounds) in guilds.entries() {
      let list: Vec<String> = sounds
         .entries()
         .into_iter()
         .map(|(_, sound)| sound.to_text())
         .collect();
      let body = format!(
         "{{\"guild_id\":\"{guild_id}\",\"soundboard_sounds\":[{}]}}",
         list.join(",")
      );
      let Some(body) = unlock_sounds(&body) else {
         continue;
      };
      if enqueue("GUILD_SOUNDBOARD_SOUNDS_UPDATE", &body).is_ok() {
         pushed += 1;
      }
   }
   log(
      Level::Info,
      &format!("unlocked the sounds of {pushed} servers"),
   );
}

struct SoundboardMic;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [discord_write, gateway, http, native, rewrite],
   description: "Plays soundboard sounds through your microphone instead of Discord's soundboard",
   version: "0.1.0",
   author: "komeniki",
   platform: ["windows-x86_64"],
   warning: "Downloads and runs native code inside Discord to mix sounds into your voice",
)]
impl Plugin for SoundboardMic {
   async fn init() -> Result<(), String> {
      let (url, sha256) = LIBRARY.ok_or("no native library for this platform in this build")?;
      HOOK.set(Some(intercept_requests(Hook::Press.into(), &Route {
         method:   Some(Method::Post),
         endpoint: Endpoint::Path(Pattern {
            prefix: "/channels/".to_owned(),
            suffix: Some("/send-soundboard-sound".to_owned()),
         }),
      })));
      if Options::load().unlock_sounds {
         let all = Filter {
            channel: None,
            guild:   None,
            author:  None,
         };
         EVENTS.set(
            [
               (Hook::Ready, "READY"),
               (Hook::UserUpdate, "USER_UPDATE"),
               (Hook::SoundList, "GUILD_CREATE"),
               (Hook::SoundList, "GUILD_SOUNDBOARD_SOUNDS_UPDATE"),
               (Hook::SoundList, "SOUNDBOARD_SOUNDS"),
               (Hook::Sound, "GUILD_SOUNDBOARD_SOUND_CREATE"),
               (Hook::Sound, "GUILD_SOUNDBOARD_SOUND_UPDATE"),
            ]
            .into_iter()
            .filter_map(|(tag, name)| intercept(tag.into(), name, all).ok())
            .collect(),
         );
         push_nitro().await;
         push_sounds().await;
      }
      // Until the user allows native code this fails, and allowing it reloads
      // the plugin. The press then stays with Discord.
      match native::load(url.to_owned(), sha256.to_owned()).await {
         Ok(id) => LIBRARY_ID.set(Some(id)),
         Err(err) => {
            log(
               Level::Warn,
               &format!("the native library didn't load: {err}"),
            )
         },
      }
      Ok(())
   }

   fn rewrite(tag: Hook, payload: &Payload) -> Verdict {
      if let Err(err) = unlock(tag, payload) {
         log(Level::Warn, &format!("can't unlock: {err}"));
      }
      Verdict::Keep
   }

   fn discord_request(_tag: Hook, request: Request, body: &Body) -> RequestVerdict {
      if RESENDING.get() > 0 || LIBRARY_ID.get().is_none() {
         return RequestVerdict::Keep;
      }
      let Some(json) = body.json() else {
         return RequestVerdict::Keep;
      };
      let Some(sound_id) = json.get("sound_id").and_then(|id| id.text()) else {
         return RequestVerdict::Keep;
      };
      let id = NEXT.get() + 1;
      NEXT.set(id);
      PENDING.with_borrow_mut(|pending| {
         pending.insert(id, Pending {
            sound_id,
            path: request.path,
            body: json.to_text(),
         });
      });
      // The download is async, so it continues in `deferred` once this handler
      // has returned.
      defer(Hook::Press.into(), id);
      RequestVerdict::Drop
   }

   async fn deferred(_tag: Hook, id: u64) {
      let Some(pending) = PENDING.with_borrow_mut(|pending| pending.remove(&id)) else {
         return;
      };
      let Some(library) = LIBRARY_ID.get() else {
         return;
      };
      let Err(err) = fetch_and_play(library, &pending.sound_id).await else {
         return;
      };
      log(
         Level::Warn,
         &format!(
            "can't play sound {} through the microphone: {err}",
            pending.sound_id
         ),
      );
      // Let Discord's soundboard play it.
      RESENDING.set(RESENDING.get() + 1);
      let sent = send(Write {
         method: WriteMethod::Post,
         path:   pending.path,
         body:   Some(pending.body),
      })
      .await;
      RESENDING.set(RESENDING.get() - 1);
      toast(if sent.is_ok() {
         "Couldn't mix the sound into your microphone, so Discord's soundboard played it"
      } else {
         "Couldn't send the soundboard sound"
      });
   }
}
