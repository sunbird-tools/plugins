//! What the Steam presence plugin decides, apart from `/proc` and the sockets:
//! which processes count as a running game, which game to show, what the store
//! said about it, how Discord's local IPC frames look and the activity sent.

use std::collections::HashMap;

/// Executables that carry `SteamAppId` without being the game: Wine's services
/// (which can outlive the game by days when the prefix is not shut down) and
/// Steam's own launch wrappers.
const INFRASTRUCTURE: [&str; 16] = [
   "services.exe",
   "svchost.exe",
   "rpcss.exe",
   "plugplay.exe",
   "winedevice.exe",
   "explorer.exe",
   "conhost.exe",
   "tabtip.exe",
   "start.exe",
   "steam.exe",
   "wineserver",
   "wine-preloader",
   "wine64-preloader",
   "reaper",
   "srt-bwrap",
   "pv-adverb",
];

/// Steam's launcher shim.
const WRAPPERS: [&str; 1] = ["steam-launch-wrapper"];

/// The Steam app id in a process's environment (`/proc/<pid>/environ`, NUL
/// separated), if it is a real game: digits only, and not 0 (no app) or 7
/// (Steam's own client).
#[must_use]
pub fn app_id_of(environ: &[u8]) -> Option<String> {
   let value = environ
      .split(|byte| *byte == 0)
      .find_map(|entry| entry.strip_prefix(b"SteamAppId="))?;
   if value.is_empty() || !value.iter().all(u8::is_ascii_digit) {
      return None;
   }
   let id = std::str::from_utf8(value).ok()?.trim_start_matches('0');
   // Leading zeros are not part of an id; a value of only zeros is app 0.
   if id.is_empty() || id == "7" {
      return None;
   }
   Some(id.to_owned())
}

/// Whether a process is Steam or Wine plumbing rather than the game, judged
/// only by its executable (`argv[0]`, the first NUL separated field of
/// `/proc/<pid>/cmdline`). A game whose install path happens to contain
/// "proton" or "reaper" still counts, since only the file name is compared.
#[must_use]
pub fn is_infrastructure(cmdline: &[u8]) -> bool {
   let argv0 = cmdline.split(|byte| *byte == 0).next().unwrap_or_default();
   let argv0 = String::from_utf8_lossy(argv0).to_lowercase();
   if argv0.is_empty() || argv0.starts_with("c:\\windows\\") {
      return true;
   }
   let name = argv0.replace('\\', "/");
   let name = name.rsplit('/').next().unwrap_or_default();
   INFRASTRUCTURE.contains(&name) || WRAPPERS.contains(&name)
}

/// The largest frame body Discord's IPC carries; a bigger length is a protocol
/// error, never an allocation.
pub const MAX_FRAME: usize = 64 * 1024;

/// An IPC frame: little-endian opcode, little-endian length, then the JSON.
#[must_use]
pub fn ipc_frame(opcode: u32, json: &str) -> Vec<u8> {
   let body = json.as_bytes();
   let mut frame = Vec::with_capacity(8 + body.len());
   frame.extend_from_slice(&opcode.to_le_bytes());
   // A body is far under 4 GiB; the cast is only for the wire type.
   #[expect(clippy::cast_possible_truncation)]
   frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
   frame.extend_from_slice(body);
   frame
}

/// Opcode and body length from a frame header; `None` when the length is over
/// [`MAX_FRAME`].
#[must_use]
pub fn frame_header(header: [u8; 8]) -> Option<(u32, usize)> {
   let opcode = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
   let length = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
   (length <= MAX_FRAME).then_some((opcode, length))
}

/// A Steam store description as plain text, for a presence line: entities
/// decoded, whitespace folded, cut to `max` characters (with an ellipsis) and
/// `None` when nothing is left. Discord wants 2 to 128 characters.
#[must_use]
pub fn plain_description(raw: &str, max: usize) -> Option<String> {
   let decoded = raw
      .replace("&quot;", "\"")
      .replace("&#39;", "'")
      .replace("&apos;", "'")
      .replace("&lt;", "<")
      .replace("&gt;", ">")
      .replace("&nbsp;", " ")
      // Last, so "&amp;quot;" reads as "&quot;" and not as a quote.
      .replace("&amp;", "&");
   let folded = decoded.split_whitespace().collect::<Vec<_>>().join(" ");
   let mut chars = folded.chars();
   let head: String = chars.by_ref().take(max).collect();
   let text = if chars.next().is_some() && max > 1 {
      let mut cut: String = head.chars().take(max - 1).collect();
      cut.push('…');
      cut
   } else {
      head
   };
   (text.chars().count() >= 2).then_some(text)
}

/// A Steam game, as far as the presence needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
   pub app_id:       String,
   pub name:         String,
   pub description:  Option<String>,
   pub header_image: Option<String>,
}

impl Game {
   /// A game from the fields of the store's `appdetails` answer, or `None` when
   /// it is not a game (a tool, DLC, a removed app) or has no usable name.
   #[must_use]
   pub fn from_store(
      app_id: &str,
      kind: &str,
      name: &str,
      short_description: Option<&str>,
      header_image: Option<&str>,
   ) -> Option<Self> {
      if kind != "game" {
         return None;
      }
      Some(Self {
         app_id:       app_id.to_owned(),
         name:         plain_description(name, 128)?,
         description:  short_description.and_then(|raw| plain_description(raw, 128)),
         // Discord fetches the image itself; only a secure link is passed on.
         header_image: header_image
            .filter(|url| url.starts_with("https://"))
            .map(str::to_owned),
      })
   }
}

/// The game to show: the one already shown while it still runs, so two games at
/// once do not flip back and forth, else the first running game `lookup` knows.
pub fn pick(
   running: &[String],
   shown: Option<&str>,
   mut lookup: impl FnMut(&str) -> Option<Game>,
) -> Option<Game> {
   if let Some(shown) = shown.filter(|shown| running.iter().any(|app_id| app_id == shown))
      && let Some(game) = lookup(shown)
   {
      return Some(game);
   }
   running.iter().find_map(|app_id| lookup(app_id))
}

/// How long a lookup that found no game is left alone before it is asked again.
pub const MISS_RETRY_MS: i64 = 5 * 60 * 1_000;

/// What the store said about each game asked for. A game found is kept for
/// good; a miss is kept for [`MISS_RETRY_MS`], so a game Steam does not list is
/// not asked about every few seconds.
#[derive(Debug, Default)]
pub struct Known {
   entries: HashMap<String, (i64, Option<Game>)>,
}

impl Known {
   /// What is known about `app_id` at `now_ms`: `None` when it has to be asked.
   #[must_use]
   pub fn get(&self, app_id: &str, now_ms: i64) -> Option<Option<Game>> {
      let (at, game) = self.entries.get(app_id)?;
      (game.is_some() || now_ms.saturating_sub(*at) < MISS_RETRY_MS).then(|| game.clone())
   }

   pub fn put(&mut self, app_id: &str, now_ms: i64, game: Option<Game>) {
      self.entries.insert(app_id.to_owned(), (now_ms, game));
   }
}

/// `text` as a JSON string literal.
#[must_use]
pub fn json_string(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for char in text.chars() {
      match char {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         control if u32::from(control) < 0x20 => {
            out.push_str(&format!("\\u{:04x}", u32::from(control)));
         },
         other => out.push(other),
      }
   }
   out.push('"');
   out
}

/// The Rich Presence activity for `game`, started `started_secs` after the Unix
/// epoch, as the JSON Discord's `SET_ACTIVITY` takes.
#[must_use]
pub fn activity_json(game: &Game, started_secs: u64, with_description: bool) -> String {
   let name = json_string(&game.name);
   let mut json = format!(
      "{{\"type\":0,\"details\":{name},\"timestamps\":{{\"start\":{started_secs}}},\
         \"buttons\":[{{\"label\":\"View on Steam\",\"url\":\"https://store.steampowered.com/app/{}\"}}],\
         \"instance\":true,\"status_display_type\":2",
      game.app_id
   );
   if with_description && let Some(text) = &game.description {
      json.push_str(&format!(",\"state\":{}", json_string(text)));
   }
   if let Some(image) = &game.header_image {
      json.push_str(&format!(
         ",\"assets\":{{\"large_image\":{},\"large_text\":{name}}}",
         json_string(image)
      ));
   }
   json.push('}');
   json
}

// Run by `cargo test` in native/, which includes this file; wasm cannot run
// them.
#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
   use super::*;

   #[test]
   fn a_game_process_reports_its_app_id() {
      assert_eq!(
         app_id_of(b"HOME=/x\0SteamAppId=1245620\0PATH=/bin"),
         Some("1245620".to_owned())
      );
      assert_eq!(app_id_of(b"SteamAppId=730"), Some("730".to_owned()));
   }

   #[test]
   fn the_steam_client_and_no_app_are_not_games() {
      assert_eq!(app_id_of(b"SteamAppId=0\0"), None);
      assert_eq!(app_id_of(b"SteamAppId=7\0"), None);
      assert_eq!(app_id_of(b"SteamAppId=007\0"), None);
      assert_eq!(app_id_of(b"SteamAppId=\0"), None);
      assert_eq!(app_id_of(b"SteamAppId=00\0"), None);
      // 70 is a game, not the client.
      assert_eq!(app_id_of(b"SteamAppId=70\0"), Some("70".to_owned()));
   }

   #[test]
   fn app_ids_are_digits_only() {
      assert_eq!(app_id_of(b"SteamAppId=12a\0"), None);
      assert_eq!(app_id_of(b"SteamAppId=-5\0"), None);
      assert_eq!(app_id_of(b"SteamAppId=1 2\0"), None);
      // Only the exact variable counts, not one that merely ends in it.
      assert_eq!(app_id_of(b"XSteamAppId=730\0"), None);
      assert_eq!(app_id_of(b"STEAMAPPID=730\0"), None);
      assert_eq!(app_id_of(b""), None);
   }

   #[test]
   fn wine_and_steam_plumbing_is_not_the_game() {
      for argv0 in [
         "C:\\windows\\system32\\services.exe",
         "c:\\windows\\system32\\svchost.exe",
         "/home/u/.steam/steam/ubuntu12_32/reaper",
         "/usr/bin/wineserver",
         "Z:\\proton\\files\\bin\\wine64-preloader",
         "/home/u/.local/share/Steam/ubuntu12_32/steam-launch-wrapper",
         "pv-adverb",
         "",
      ] {
         assert!(
            is_infrastructure(format!("{argv0}\0--arg\0").as_bytes()),
            "{argv0}"
         );
      }
   }

   #[test]
   fn a_game_with_proton_or_reaper_in_its_path_still_counts() {
      for argv0 in [
         "Z:\\games\\proton-fan\\game.exe",
         "/home/u/games/reaper-of-souls/bin/game",
         "/home/u/.steam/steam/steamapps/common/Proton 9/files/bin/game.exe",
         "D:\\Games\\Cyberpunk 2077\\bin\\x64\\Cyberpunk2077.exe",
      ] {
         assert!(
            !is_infrastructure(format!("{argv0}\0").as_bytes()),
            "{argv0}"
         );
      }
   }

   #[test]
   fn frames_round_trip() {
      let frame = ipc_frame(1, "{\"cmd\":\"SET_ACTIVITY\"}");
      let header: [u8; 8] = frame[..8].try_into().unwrap();
      assert_eq!(frame_header(header), Some((1, frame.len() - 8)));
      assert_eq!(&frame[8..], b"{\"cmd\":\"SET_ACTIVITY\"}");
      // The handshake is opcode 0.
      assert_eq!(&ipc_frame(0, "{}")[..4], &[0, 0, 0, 0]);
   }

   #[test]
   fn an_oversized_frame_is_refused() {
      let mut header = [0_u8; 8];
      header[4..].copy_from_slice(&u32::MAX.to_le_bytes());
      assert_eq!(frame_header(header), None);
      header[4..].copy_from_slice(&u32::try_from(MAX_FRAME).unwrap().to_le_bytes());
      assert_eq!(frame_header(header), Some((0, MAX_FRAME)));
   }

   #[test]
   fn descriptions_read_as_plain_text() {
      assert_eq!(
         plain_description("Fight &quot;the&quot; dark &amp; win&#39;s", 128).as_deref(),
         Some("Fight \"the\" dark & win's")
      );
      assert_eq!(
         plain_description("a\n\n  b\tc", 128).as_deref(),
         Some("a b c")
      );
      assert_eq!(
         plain_description("&amp;quot;", 128).as_deref(),
         Some("&quot;")
      );
   }

   #[test]
   fn descriptions_are_cut_and_never_too_short() {
      let long = "x".repeat(300);
      let cut = plain_description(&long, 128).unwrap();
      assert_eq!(cut.chars().count(), 128);
      assert!(cut.ends_with('…'));
      assert_eq!(
         plain_description(&"y".repeat(128), 128)
            .unwrap()
            .chars()
            .count(),
         128
      );
      assert_eq!(plain_description("", 128), None);
      assert_eq!(plain_description("   \n ", 128), None);
      // One character is under Discord's minimum.
      assert_eq!(plain_description("a", 128), None);
      // Multi-byte text is cut on characters.
      assert_eq!(
         plain_description(&"é".repeat(200), 10)
            .unwrap()
            .chars()
            .count(),
         10
      );
   }

   fn game() -> Game {
      Game {
         app_id:       "1245620".to_owned(),
         name:         "ELDEN RING".to_owned(),
         description:  Some("A fantasy action RPG".to_owned()),
         header_image: Some("https://cdn.example/header.jpg".to_owned()),
      }
   }

   fn parsed(json: &str) -> serde_json::Value {
      serde_json::from_str(json).expect("the activity is valid JSON")
   }

   #[test]
   fn only_a_game_with_a_name_is_a_game() {
      let made = Game::from_store("1", "game", "Name", Some("Text"), Some("https://h/i.jpg"));
      assert_eq!(
         made.unwrap().header_image.as_deref(),
         Some("https://h/i.jpg")
      );
      assert_eq!(Game::from_store("1", "dlc", "Pack", None, None), None);
      assert_eq!(Game::from_store("1", "game", "  ", None, None), None);
      assert_eq!(
         Game::from_store("1", "game", "x", None, None),
         None,
         "one character is under Discord's minimum"
      );
      // Plain http is dropped: the image is shown by Discord, never fetched
      // here.
      let plain = Game::from_store("1", "game", "Name", None, Some("http://h/i.jpg")).unwrap();
      assert_eq!(plain.header_image, None);
   }

   #[test]
   fn the_game_already_shown_stays_while_it_runs() {
      let running = ["10".to_owned(), "20".to_owned()];
      let mut asked = Vec::new();
      let lookup = |id: &str| {
         asked.push(id.to_owned());
         Game::from_store(id, "game", &format!("Game {id}"), None, None)
      };
      assert_eq!(pick(&running, Some("20"), lookup).unwrap().app_id, "20");
      // Only the shown game was looked up.
      assert_eq!(asked, ["20"]);
   }

   #[test]
   fn a_new_game_is_the_first_one_steam_lists() {
      let running = ["10".to_owned(), "20".to_owned(), "30".to_owned()];
      let lookup = |id: &str| {
         // 10 is a tool, not a game.
         (id != "10")
            .then(|| Game::from_store(id, "game", &format!("Game {id}"), None, None))
            .flatten()
      };
      assert_eq!(pick(&running, None, lookup).unwrap().app_id, "20");
      // The shown game stopped running: the next one takes over.
      assert_eq!(
         pick(&["30".to_owned()], Some("20"), lookup).unwrap().app_id,
         "30"
      );
      assert_eq!(pick(&[], Some("20"), lookup), None);
   }

   #[test]
   fn a_game_found_is_remembered_and_a_miss_is_retried_later() {
      let mut known = Known::default();
      assert_eq!(known.get("1", 0), None, "never asked");
      known.put("1", 0, game_named("1"));
      known.put("2", 0, None);
      // A game stays for good.
      assert!(known.get("1", i64::MAX / 2).unwrap().is_some());
      // A miss is left alone for a few minutes, then asked about again.
      assert_eq!(known.get("2", MISS_RETRY_MS - 1), Some(None));
      assert_eq!(known.get("2", MISS_RETRY_MS), None);
   }

   fn game_named(id: &str) -> Option<Game> {
      Game::from_store(id, "game", "Some Game", None, None)
   }

   #[test]
   fn the_activity_names_the_game_and_links_to_steam() {
      let activity = parsed(&activity_json(&game(), 1_800_000_000, true));
      assert_eq!(activity["details"], "ELDEN RING");
      assert_eq!(activity["state"], "A fantasy action RPG");
      assert_eq!(activity["timestamps"]["start"], 1_800_000_000);
      assert_eq!(activity["buttons"][0]["label"], "View on Steam");
      assert_eq!(
         activity["buttons"][0]["url"],
         "https://store.steampowered.com/app/1245620"
      );
      assert_eq!(
         activity["assets"]["large_image"],
         "https://cdn.example/header.jpg"
      );
      assert_eq!(activity["assets"]["large_text"], "ELDEN RING");
      assert_eq!(activity["status_display_type"], 2);
   }

   #[test]
   fn the_description_can_be_left_out_and_a_bare_game_has_no_extras() {
      assert!(
         parsed(&activity_json(&game(), 1, false))
            .get("state")
            .is_none()
      );
      let bare = Game {
         description: None,
         header_image: None,
         ..game()
      };
      let activity = parsed(&activity_json(&bare, 1, true));
      assert!(activity.get("state").is_none());
      assert!(activity.get("assets").is_none());
   }

   #[test]
   fn quotes_and_control_characters_cannot_break_the_json() {
      let nasty = Game {
         name: "Say \"hi\" \\ \n\t\u{1}end".to_owned(),
         ..game()
      };
      let activity = parsed(&activity_json(&nasty, 1, true));
      assert_eq!(activity["details"], "Say \"hi\" \\ \n\t\u{1}end");
      assert_eq!(parsed(&json_string("é\u{1f}\"")), "é\u{1f}\"");
   }
}
