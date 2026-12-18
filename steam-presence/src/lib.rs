//! Shows the Steam game running on this machine as Discord Rich Presence.
//!
//! Discord's Linux client does not detect running Steam games by itself. This
//! plugin owns the settings, the schedule, Steam's store lookup and the
//! activity. A native helper (`native/`), loaded through the `native` grant,
//! does the two things wasm cannot: look for running games in `/proc` and talk
//! to Discord's local IPC socket.

pub mod steam;

use std::cell::{
   Cell,
   RefCell,
};

use steam::{
   Game,
   Known,
};
use sunbird::plugin::{
   host::{
      current_user,
      defer,
      now,
      sleep,
   },
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   native::{
      call,
      load,
   },
};

/// `deferred` tag: the loop that looks for games.
const LOOP: u32 = 1;
/// The helper CI built for this version, pinned by its SHA-256.
const HELPER: Option<(&str, &str)> = match (
   option_env!("STEAM_PRESENCE_NATIVE_LINUX_X86_64_URL"),
   option_env!("STEAM_PRESENCE_NATIVE_LINUX_X86_64_SHA256"),
) {
   (Some(url), Some(sha256)) => Some((url, sha256)),
   _ => None,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "interval",
      title = "Check every (seconds)",
      description = "How often to look for a running Steam game; at least 5",
      default = 15.0
   )]
   interval:         f64,
   #[setting(
      key = "showDescription",
      title = "Show the game's description",
      description = "Show Steam's short description under the game's name",
      default = true
   )]
   show_description: bool,
}

/// What is shown now, and for whom.
#[derive(Clone, PartialEq, Eq)]
struct Shown {
   app_id:       String,
   user:         Option<u64>,
   description:  bool,
   started_secs: u64,
}

thread_local! {
   static LIBRARY: Cell<Option<u32>> = const { Cell::new(None) };
   static KNOWN: RefCell<Known> = RefCell::new(Known::default());
   static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
   static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn log(level: Level, text: &str) {
   write(level, &format!("steam-presence: {text}"));
}

fn now_ms() -> i64 {
   i64::try_from(now()).unwrap_or(i64::MAX)
}

/// Runs helper export `name` with `arg` and returns its answer as text.
fn ask(name: &str, arg: &str) -> Result<String, String> {
   let library = LIBRARY.get().ok_or("the helper is not loaded")?;
   match call(library, name, arg.as_bytes())? {
      Some(bytes) => String::from_utf8(bytes).map_err(|err| err.to_string()),
      None => Err(format!("the helper gave no answer to {name}")),
   }
}

fn running_games() -> Vec<String> {
   let Ok(answer) = ask("steam_running_games", "") else {
      return Vec::new();
   };
   Value::parse(&answer)
      .map(|list| list.items().iter().filter_map(Value::text).collect())
      .unwrap_or_default()
}

async fn fetch_game(app_id: &str) -> Option<Game> {
   let response = fetch(Request {
      method:  Method::Get,
      url:     format!("https://store.steampowered.com/api/appdetails?appids={app_id}"),
      headers: vec![],
      body:    None,
   })
   .await
   .ok()?;
   if response.status != 200 {
      return None;
   }
   let answer = Value::parse(&String::from_utf8(response.body).ok()?)?;
   let entry = answer.get(app_id)?;
   if !entry.get("success")?.boolean()? {
      return None;
   }
   let data = entry.get("data")?;
   let text = |key: &str| data.get(key)?.text();
   Game::from_store(
      app_id,
      &text("type")?,
      &text("name")?,
      text("short_description").as_deref(),
      text("header_image").as_deref(),
   )
}

/// Asks the store about `app_id` unless that is already known.
async fn learn(app_id: &str) {
   if KNOWN
      .with_borrow(|known| known.get(app_id, now_ms()))
      .is_some()
   {
      return;
   }
   let game = fetch_game(app_id).await;
   KNOWN.with_borrow_mut(|known| known.put(app_id, now_ms(), game));
}

/// Tells the helper what to show, or to take it down.
fn show(user: Option<u64>, activity: Option<&str>) -> Result<(), String> {
   let user = user.map_or_else(|| "null".to_owned(), |user| user.to_string());
   let request = format!(
      "{{\"user\":{user},\"activity\":{}}}",
      activity.unwrap_or("null")
   );
   match ask("steam_set_activity", &request)?.as_str() {
      "ok" => Ok(()),
      other => Err(other.to_owned()),
   }
}

/// Logs what the helper had trouble with, once per message.
fn report_helper_trouble() {
   let Ok(status) = ask("steam_status", "") else {
      return;
   };
   let error = Value::parse(&status).and_then(|status| status.get("last_error")?.text());
   if LAST_ERROR.with_borrow(|last| *last != error) {
      if let Some(why) = &error {
         log(Level::Warn, &format!("Discord: {why}"));
      }
      LAST_ERROR.set(error);
   }
}

async fn tick() {
   let running = running_games();
   for app_id in &running {
      learn(app_id).await;
   }
   let options = Options::load();
   // Without a known account the helper would pick whichever socket answers
   // first, which can be another account's. Wait until Sunbird says who it is.
   let Some(user) = current_user() else {
      return;
   };
   let shown = SHOWN.with_borrow(Clone::clone);
   let now = now_ms();
   let game = steam::pick(
      &running,
      shown.as_ref().map(|shown| shown.app_id.as_str()),
      |app_id| KNOWN.with_borrow(|known| known.get(app_id, now)).flatten(),
   );
   let wanted = game.as_ref().map(|game| {
      Shown {
         app_id:       game.app_id.clone(),
         user:         Some(user),
         description:  options.show_description,
         // The same game keeps its start time through a settings change or an
         // account switch.
         started_secs: shown
            .as_ref()
            .filter(|shown| shown.app_id == game.app_id)
            .map_or(now_secs(), |shown| shown.started_secs),
      }
   });
   if wanted != shown {
      let activity = game
         .as_ref()
         .zip(wanted.as_ref())
         .map(|(game, wanted)| steam::activity_json(game, wanted.started_secs, wanted.description));
      match show(Some(user), activity.as_deref()) {
         Ok(()) => {
            match &game {
               Some(game) => {
                  log(
                     Level::Info,
                     &format!("playing {} ({})", game.name, game.app_id),
                  )
               },
               None => log(Level::Info, "no game running"),
            }
            SHOWN.set(wanted);
         },
         // Left as it was, so the next tick tries again.
         Err(why) => log(Level::Warn, &why),
      }
   }
   report_helper_trouble();
}

fn now_secs() -> u64 {
   now() / 1000
}

struct SteamPresence;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [http, native],
   enabled: false,
   platform: ["linux-x86_64"],
   warning: "Downloads and runs a native helper inside Discord that reads which Steam game is \
             running and talks to Discord's local socket",
   description: "Shows the Steam game you are playing as Rich Presence",
   version: "1.0.0",
   author: "DarkPhilosophy",
)]
impl Plugin for SteamPresence {
   async fn init() -> Result<(), String> {
      let (url, sha256) = HELPER.ok_or("no native helper in this build")?;
      let library = load(url.to_owned(), sha256.to_owned()).await?;
      LIBRARY.set(Some(library));
      defer(LOOP, 0);
      Ok(())
   }

   async fn deferred(tag: u32, _id: u64) {
      if tag != LOOP {
         return;
      }
      loop {
         tick().await;
         let seconds = Options::load().interval.clamp(5.0, 3600.0);
         #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
         sleep((seconds * 1000.0) as u32).await;
      }
   }
}
