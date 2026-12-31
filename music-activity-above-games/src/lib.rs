//! Music Activity Above Games
//!
//! What it's for:
//!   Your Discord profile shows the song you're listening to as "Listening to ...":
//!   YouTube Music through Pear Desktop's Discord Rich Presence plugin
//!   (github.com/pear-devs/pear-desktop), or Spotify through Discord's Spotify
//!   connection. When you're also in a game, Discord always draws the game on top
//!   and the song underneath. This plugin moves the song above the game, with both
//!   still showing.
//!
//! How it works:
//!   Discord's apps sort your activities by type when they draw your profile, and
//!   games (Playing) rank above Listening. Competing ranks above Playing and doesn't
//!   count as a second game, so changing the song's type from Listening to Competing
//!   puts it first. Phoenix sends your activities to Discord in a presence update
//!   (gateway opcode 3); this plugin edits the song's type in that update just before
//!   it goes out. Nothing else in the update is changed.
//!
//! What people see:
//!   "Competing in YouTube Music" (or Spotify) with the song, artist, album art and
//!   timer, above "Playing <your game>".
//!
//! Needs:
//!   Discord Phoenix (desktop) with Sunbird. For YouTube Music: Pear Desktop with its
//!   Discord Rich Presence plugin on. For Spotify: Discord's Spotify connection, and
//!   "Apply to" set to "Any music app".

use std::cell::RefCell;

use sunbird::plugin::{
   gateway_send::{
      SendHook,
      intercept,
   },
   json::{
      Kind as JsonKind,
      Value as Json,
   },
   settings::{
      Choice,
      Kind,
      Select,
      Spec,
      SwitchSpec,
      Value as SettingValue,
      define,
      get,
   },
   ui::{
      copy,
      open_url,
      toast,
   },
};
use sunbird_sdk::SendOp;

use crate::exports::sunbird::plugin::gateway_send_handler::Verdict;

const PLAYING: u32 = 0;
const LISTENING: i64 = 2;
const WATCHING: u32 = 3;
const COMPETING: u32 = 5;

const PEAR_GITHUB: &str = "https://github.com/pear-devs/pear-desktop";

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   PresenceUpdate,
}

thread_local! {
   // The hook stays on while this is held.
   static SEND_HOOK: RefCell<Option<SendHook>> = const { RefCell::new(None) };
}

fn type_for_mode(mode: &str) -> Option<u32> {
   match mode {
      "competing" => Some(COMPETING),
      "watching" => Some(WATCHING),
      "playing" => Some(PLAYING),
      _ => None,
   }
}

fn select(key: &str, title: &str, description: &str, options: &[(&str, &str)], default: &str) -> Spec {
   Spec {
      key:         key.to_owned(),
      title:       title.to_owned(),
      description: Some(description.to_owned()),
      kind:        Kind::Select(Select {
         options: options
            .iter()
            .map(|(value, label)| {
               Choice {
                  value: (*value).to_owned(),
                  label: (*label).to_owned(),
               }
            })
            .collect(),
         default: default.to_owned(),
      }),
   }
}

fn define_settings() {
   define(&[
      Spec {
         key:         "pearGitHub".to_owned(),
         title:       "Open Pear Desktop on GitHub".to_owned(),
         description: Some(format!(
            "{PEAR_GITHUB}, the YouTube Music desktop app this plugin is made for"
         )),
         kind:        Kind::Button(None),
      },
      select(
         "mode",
         "Show the song as",
         "Competing: the song shows above your game with an elapsed timer. Watching: the song shows below your game with a progress bar. Playing: the song takes your game's place and the game is hidden. Listening: Discord's normal card with a progress bar, below your game.",
         &[
            ("competing", "Competing: above the game"),
            ("watching", "Watching: below the game"),
            ("playing", "Playing: replaces the game"),
            ("off", "Listening: Discord's default, below the game"),
         ],
         "competing",
      ),
      select(
         "scope",
         "Apply to",
         "YouTube Music only: changes just Pear Desktop's activity. Any music app: also changes Spotify and other apps that show as Listening.",
         &[
            ("youtube-music", "YouTube Music only (Pear Desktop)"),
            ("all", "Any music app (Spotify too)"),
         ],
         "youtube-music",
      ),
      Spec {
         key:         "whenPaused".to_owned(),
         title:       "Keep it while paused".to_owned(),
         description: Some(
            "On: a paused song keeps its spot with a pause icon and a 0:00 timer. Off: a paused song goes back to a normal Listening card below your game."
               .to_owned(),
         ),
         kind:        Kind::Switch(SwitchSpec {
            default: false,
            holds:   None,
         }),
      },
   ]);
}

fn text_setting(key: &str, default: &str) -> String {
   match get(key) {
      SettingValue::Text(text) => text,
      _ => default.to_owned(),
   }
}

fn switch_setting(key: &str, default: bool) -> bool {
   match get(key) {
      SettingValue::Switch(on) => on,
      _ => default,
   }
}

fn is_youtube_music(activity: &Json) -> bool {
   activity
      .get("name")
      .and_then(|name| name.text())
      .is_some_and(|name| name.to_lowercase().contains("youtube music"))
}

fn is_playing(activity: &Json) -> bool {
   activity
      .get("timestamps")
      .and_then(|timestamps| timestamps.get("end"))
      .is_some_and(|end| end.kind() == JsonKind::Number)
}

fn should_change(activity: &Json, all: bool, when_paused: bool) -> bool {
   activity.get("type").is_some_and(|kind| {
      kind.kind() == JsonKind::Number && kind.number() == Some(LISTENING as f64)
   }) && (all || is_youtube_music(activity))
      && (when_paused || is_playing(activity))
}

fn rewrite(d: &str) -> Option<String> {
   let ty = type_for_mode(&text_setting("mode", "competing"))?;
   let all = text_setting("scope", "youtube-music") == "all";
   let when_paused = switch_setting("whenPaused", false);
   let payload = Json::parse(d)?;
   let activities = payload.get("activities")?;
   if activities.kind() != JsonKind::Array {
      return None;
   }
   let items = activities.items();
   if !items
      .iter()
      .any(|activity| should_change(activity, all, when_paused))
   {
      return None;
   }
   let changed = items
      .iter()
      .map(|activity| {
         if should_change(activity, all, when_paused) {
            let copy = Json::parse(&activity.to_text())?;
            copy.set("type", &ty.to_string()).then(|| copy.to_text())
         } else {
            Some(activity.to_text())
         }
      })
      .collect::<Option<Vec<_>>>()?;
   payload
      .set("activities", &format!("[{}]", changed.join(",")))
      .then(|| payload.to_text())
}

struct MusicActivityAboveGames;

#[sunbird_sdk::plugin(
   tags: Hook,
   grants: [gateway_send],
   description: "Shows the song you're listening to (YouTube Music via Pear Desktop, or Spotify) above the game you're playing on your Discord profile",
   version: "2.3.0",
   author: "cenci",
)]
impl Plugin for MusicActivityAboveGames {
   async fn init() -> Result<(), String> {
      define_settings();
      let hook = intercept(Hook::PresenceUpdate.into(), SendOp::PresenceUpdate.op())
         .map_err(|error| format!("{error:?}"))?;
      SEND_HOOK.with_borrow_mut(|held| *held = Some(hook));
      Ok(())
   }

   async fn setting_pressed(key: String) {
      if key != "pearGitHub" {
         return;
      }
      if open_url(PEAR_GITHUB).is_ok() {
         return;
      }
      copy(PEAR_GITHUB);
      toast("Pear Desktop's GitHub link copied to the clipboard");
   }

   fn gateway_send(_tag: Hook, _op: u32, d: String) -> Verdict {
      rewrite(&d).map_or(Verdict::Keep, Verdict::Replace)
   }
}
