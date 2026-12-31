//! The helper's exports, called the way Sunbird calls them: `init`, the three
//! calls with a reply function, and `unload`, against a fake Discord.
#![cfg(target_os = "linux")]

mod common;

use std::{
   ffi::c_void,
   process::{
      Child,
      Command,
   },
   ptr,
   thread,
   time::Duration,
};

use common::{
   TempDir,
   serve,
   wait_until,
};
use steam_presence_native::{
   steam_running_games,
   steam_set_activity,
   steam_status,
   sunbird_native_init,
   sunbird_native_unload,
};

/// What Sunbird's reply function does: copy the bytes into the slot.
unsafe extern "C" fn take(slot: *mut c_void, bytes: *const u8, len: usize) {
   // SAFETY: `slot` is the `Option<String>` the test passes, and the helper
   // passes `len` readable bytes.
   unsafe {
      let text = String::from_utf8_lossy(std::slice::from_raw_parts(bytes, len)).into_owned();
      *slot.cast::<Option<String>>() = Some(text);
   }
}

/// A call as Sunbird makes it. `None` when the export did not answer.
macro_rules! call {
   ($export:ident, $arg:expr) => {{
      let mut answer = None::<String>;
      let arg: &[u8] = $arg;
      // SAFETY: `arg` and `answer` outlive the call, and `take` has the reply
      // type.
      unsafe { $export(arg.as_ptr(), arg.len(), take, (&raw mut answer).cast()) };
      answer
   }};
}

/// A process that carries `SteamAppId` like a Steam game does, and is not
/// Wine's plumbing: `sleep` run with the variable set.
fn fake_game(app_id: &str) -> Child {
   Command::new("sleep")
      .arg("30")
      .env("SteamAppId", app_id)
      .spawn()
      .expect("sleep exists")
}

#[test]
fn the_exports_work_as_sunbird_calls_them() {
   let dir = TempDir::new("abi");
   let discord = serve(&dir.0, 0, "111", false);
   // SAFETY: the test owns the process environment; nothing else runs here.
   unsafe { std::env::set_var("XDG_RUNTIME_DIR", &dir.0) };
   // SAFETY: Sunbird passes its `Api`, which the helper ignores.
   assert_eq!(unsafe { sunbird_native_init(ptr::null()) }, 0);

   // A running game is found by its app id, a process without one is not.
   let mut game = fake_game("424242");
   let mut other = Command::new("sleep").arg("30").spawn().unwrap();
   thread::sleep(Duration::from_millis(200));
   let games = call!(steam_running_games, b"").expect("an answer");
   assert!(games.contains("\"424242\""), "{games}");
   game.kill().unwrap();
   other.kill().unwrap();
   game.wait().unwrap();
   other.wait().unwrap();
   wait_until(|| !call!(steam_running_games, b"").unwrap().contains("424242"));

   // Showing an activity reaches the account's socket, and status says so.
   let shown = call!(
      steam_set_activity,
      br#"{"user":111,"activity":{"details":"Game"}}"#
   );
   assert_eq!(shown.as_deref(), Some("ok"));
   wait_until(|| discord.sets() == [r#"{"details":"Game"}"#]);
   wait_until(|| {
      let status = call!(steam_status, b"").unwrap();
      status.contains("\"connected\":true") && status.contains("\"shown\":true")
   });

   // A request that is not understood is refused, not acted on.
   let refused = call!(steam_set_activity, b"not json").unwrap();
   assert!(refused.starts_with("error:"), "{refused}");
   assert_eq!(discord.sets().len(), 1);

   // Taking it down, then unloading takes down anything still shown.
   assert_eq!(
      call!(steam_set_activity, br#"{"user":111,"activity":null}"#).as_deref(),
      Some("ok")
   );
   wait_until(|| discord.sets().last().is_some_and(|last| last == "null"));
   assert_eq!(
      call!(
         steam_set_activity,
         br#"{"user":111,"activity":{"details":"Again"}}"#
      )
      .as_deref(),
      Some("ok")
   );
   wait_until(|| discord.sets().len() == 3);
   // SAFETY: Sunbird calls this once when the plugin unloads.
   unsafe { sunbird_native_unload() };
   wait_until(|| discord.sets().len() == 4);
   assert_eq!(discord.sets()[3], "null");
   // After unload the helper answers that it is not running.
   assert_eq!(
      call!(steam_set_activity, br#"{"user":111,"activity":null}"#).as_deref(),
      Some("error: the helper is not running")
   );
}
